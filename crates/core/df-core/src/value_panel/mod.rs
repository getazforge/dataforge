//! The value panel of one cell (GRD-009). A large value is never read whole: the panel
//! asks the server for its size and first chunk, and for the next chunk as the user
//! scrolls towards it.

mod format;
mod held;
mod reading;

use std::fmt::Write as _;
use std::sync::Arc;

use df_driver_api::{Canceller, ColumnInfo, Engine, ExecOutcome, Row, Session};

use crate::CoreError;
use crate::grid::quoting::quote_for;
use crate::grid::{Dml, RowId, bytes};
pub use held::HeldValue;
pub use reading::Reading;

/// Read per request: bytes of a binary value, characters of any other.
pub const CHUNK_SIZE: u64 = 64 * 1024;

const HEX_BYTES_PER_LINE: usize = 16;

/// The part of the cell read so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Null,
    Binary(Vec<u8>),
    /// Any other type, as the server writes it as text.
    Text(String),
}

/// A piece of a value, which follows those read before it.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub content: Content,
    /// Of the whole value: bytes when binary, characters otherwise.
    pub size: u64,
    /// The value goes on after this part.
    pub more: bool,
}

/// Whether [`ValuePanel`] can read the values of the engine.
pub fn reads_parts(engine: Engine) -> bool {
    matches!(engine, Engine::Postgres | Engine::MySql | Engine::MariaDb)
}

#[derive(Debug)]
pub struct ValuePanel {
    session: Box<dyn Session>,
    cell: Cell,
    /// Of the whole value: bytes when binary, characters otherwise.
    size: u64,
    /// How much of `size` is in `content`, in the same unit.
    loaded: u64,
    content: Content,
}

/// Where the value is.
#[derive(Debug)]
struct Cell {
    /// PostgreSQL, MySQL or MariaDB, checked on opening.
    engine: Engine,
    /// Already quoted.
    table: String,
    /// Of the whole table: the types of the key say how to bind it.
    columns: Vec<ColumnInfo>,
    column: String,
    binary: bool,
    row: RowId,
}

impl Cell {
    fn quoted_column(&self) -> String {
        quote_for(self.engine)(&self.column).into_owned()
    }

    /// The chunk starting `offset` units into the value.
    fn chunk(&self, offset: u64) -> String {
        let column = self.quoted_column();
        // Positions in SQL start at 1.
        let from = offset + 1;
        match self.engine {
            Engine::MySql | Engine::MariaDb => format!("substring({column}, {from}, {CHUNK_SIZE})"),
            _ if self.binary => format!("substring({column} from {from} for {CHUNK_SIZE})"),
            _ => format!("substr({column}::text, {from}, {CHUNK_SIZE})"),
        }
    }

    /// The size of the whole value and its first chunk, in one statement.
    fn open_statement(&self) -> Result<Dml, CoreError> {
        let column = self.quoted_column();
        let size = match self.engine {
            _ if self.binary => format!("octet_length({column})"),
            Engine::MySql | Engine::MariaDb => format!("char_length({column})"),
            _ => format!("length({column}::text)"),
        };
        self.select(&format!("{size}, {}", self.chunk(0)))
    }

    fn chunk_statement(&self, offset: u64) -> Result<Dml, CoreError> {
        self.select(&self.chunk(offset))
    }

    fn select(&self, list: &str) -> Result<Dml, CoreError> {
        Dml::select_row(self.engine, list, &self.table, &self.columns, &self.row)
    }

    /// The bytes of a binary chunk as the driver gives it: `0x` hex from MySQL,
    /// PostgreSQL's `\x` hex from a `bytea`.
    fn bytes_of(&self, text: &str) -> Result<Vec<u8>, CoreError> {
        match self.engine {
            Engine::MySql | Engine::MariaDb => bytes::from_shown(text),
            _ => text.strip_prefix("\\x").and_then(bytes::decode_hex),
        }
        .ok_or_else(|| CoreError::UnexpectedResult("a binary value is not in hex form".to_owned()))
    }
}

impl ValuePanel {
    /// Opens the cell `column` of the row of `schema.table` that `row` names, on its own
    /// session, connected to an `engine` server, holding the first chunk of the value.
    pub async fn open(
        mut session: Box<dyn Session>,
        engine: Engine,
        schema: &str,
        table: &str,
        row: RowId,
        column: &str,
    ) -> Result<Self, CoreError> {
        if !reads_parts(engine) {
            return Err(CoreError::UnsupportedEngine(engine));
        }
        let details = session.describe_table(schema, table).await?;
        if details.columns.is_empty() {
            return Err(CoreError::TableNotFound(format!("{schema}.{table}")));
        }
        let info = details
            .columns
            .iter()
            .find(|c| c.name == column)
            .ok_or_else(|| CoreError::UnknownColumn(column.to_owned()))?;
        let binary = match engine {
            Engine::MySql | Engine::MariaDb => {
                bytes::byte_type(engine, &details.columns, column).is_some()
            }
            _ => info.type_name == "bytea",
        };
        let quote = quote_for(engine);
        let cell = Cell {
            engine,
            table: format!("{}.{}", quote(schema), quote(table)),
            column: column.to_owned(),
            binary,
            columns: details.columns,
            row,
        };
        let mut values = read_row(session.as_mut(), &cell.open_statement()?)
            .await?
            .into_iter();
        let (size, chunk) = (values.next().flatten(), values.next().flatten());
        let (size, content) = match (size, chunk) {
            (Some(size), Some(chunk)) => {
                let size = size.parse().map_err(|_| {
                    CoreError::UnexpectedResult(format!("the size of the value is `{size}`"))
                })?;
                let content = if cell.binary {
                    Content::Binary(cell.bytes_of(&chunk)?)
                } else {
                    Content::Text(chunk)
                };
                (size, content)
            }
            _ => (0, Content::Null),
        };
        Ok(Self {
            session,
            cell,
            size,
            loaded: size.min(CHUNK_SIZE),
            content,
        })
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    /// The size of the whole value as shown, such as `1 MiB`.
    pub fn size_label(&self) -> String {
        match self.content {
            Content::Null => "NULL".to_owned(),
            Content::Binary(_) => human_size(self.size),
            Content::Text(_) => reading::characters(self.size),
        }
    }

    pub fn has_more(&self) -> bool {
        self.loaded < self.size
    }

    /// Reads the chunk after the ones held, as scrolling to the end does. Does nothing
    /// once the whole value is held.
    pub async fn load_more(&mut self) -> Result<(), CoreError> {
        if !self.has_more() {
            return Ok(());
        }
        let statement = self.cell.chunk_statement(self.loaded)?;
        let chunk = read_row(self.session.as_mut(), &statement)
            .await?
            .into_iter()
            .next()
            .flatten()
            .ok_or_else(changed)?;
        let expected = (self.size - self.loaded).min(CHUNK_SIZE);
        match &mut self.content {
            Content::Binary(held) => {
                let bytes = self.cell.bytes_of(&chunk)?;
                if bytes.len() as u64 != expected {
                    return Err(changed());
                }
                held.extend(bytes);
            }
            Content::Text(held) => {
                if chunk.chars().count() as u64 != expected {
                    return Err(changed());
                }
                held.push_str(&chunk);
            }
            Content::Null => return Err(changed()),
        }
        self.loaded += expected;
        Ok(())
    }

    /// What was read on opening.
    pub fn first_part(&self) -> Part {
        self.part(self.content.clone())
    }

    /// [`Self::load_more`], answering with what it read.
    pub async fn next_part(&mut self) -> Result<Part, CoreError> {
        let held = match &self.content {
            Content::Null => 0,
            Content::Binary(bytes) => bytes.len(),
            Content::Text(text) => text.len(),
        };
        self.load_more().await?;
        Ok(self.part(match &self.content {
            Content::Null => Content::Null,
            Content::Binary(bytes) => Content::Binary(bytes[held..].to_vec()),
            Content::Text(text) => Content::Text(text[held..].to_owned()),
        }))
    }

    fn part(&self, content: Content) -> Part {
        Part {
            content,
            size: self.size,
            more: self.has_more(),
        }
    }

    /// Cancels the read that is running.
    pub fn canceller(&self) -> Arc<dyn Canceller> {
        self.session.canceller()
    }

    /// Lets go of the value, for its session to open another.
    pub fn into_session(self) -> Box<dyn Session> {
        self.session
    }

    /// The hex view of the binary bytes held from `offset` on: per line, the position,
    /// sixteen bytes in hex and the printable ones as ASCII. Empty for other content.
    pub fn hex_view(&self, offset: usize) -> String {
        match &self.content {
            Content::Binary(bytes) => hex_view(bytes.get(offset..).unwrap_or_default(), offset),
            Content::Null | Content::Text(_) => String::new(),
        }
    }

    pub fn take_sent(&mut self) -> Vec<String> {
        self.session.take_sent()
    }
}

/// A byte count in binary units, with at most one decimal.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 1023.95 and above would round to "1024" of the smaller unit.
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let number = format!("{value:.1}");
    let number = number.strip_suffix(".0").unwrap_or(&number);
    format!("{number} {}", UNITS[unit])
}

async fn read_row(session: &mut dyn Session, statement: &Dml) -> Result<Row, CoreError> {
    match session
        .execute_with_params(&statement.sql, &statement.params, 1)
        .await?
    {
        ExecOutcome::Rows(rows) => rows.rows.into_iter().next(),
        ExecOutcome::Command { .. } => None,
    }
    .ok_or_else(changed)
}

fn changed() -> CoreError {
    CoreError::UnexpectedResult(
        "the row or its value changed or was deleted since it was read".to_owned(),
    )
}

fn hex_view(bytes: &[u8], offset: usize) -> String {
    let mut view = String::new();
    for (line, chunk) in bytes.chunks(HEX_BYTES_PER_LINE).enumerate() {
        // Writing to a String cannot fail.
        let _ = write!(view, "{:08x} ", offset + line * HEX_BYTES_PER_LINE);
        for byte in chunk {
            let _ = write!(view, " {byte:02x}");
        }
        let padding = (HEX_BYTES_PER_LINE - chunk.len()) * 3 + 2;
        let _ = write!(view, "{:padding$}", "");
        view.extend(chunk.iter().map(|&b| match b {
            b' '..=b'~' => char::from(b),
            _ => '.',
        }));
        view.push('\n');
    }
    view
}

#[cfg(test)]
mod tests;
