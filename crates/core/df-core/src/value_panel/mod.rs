//! The value panel of one cell (GRD-009). A large value is never read whole: the panel
//! asks the server for its size and first chunk, and for the next chunk as the user
//! scrolls towards it.

use std::fmt::Write as _;

use df_driver_api::{Engine, ExecOutcome, Row, Session};
use df_sql::quote;

use crate::CoreError;
use crate::grid::{Dml, RowId};

/// Read per request: bytes of a binary value, characters of any other.
pub const CHUNK_SIZE: u64 = 64 * 1024;

const HEX_BYTES_PER_LINE: usize = 16;

/// The part of the cell read so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Null,
    Binary(Vec<u8>),
    /// Any other type, as the text the server casts it to.
    Text(String),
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
    /// Already quoted.
    table: String,
    column: String,
    binary: bool,
    row: RowId,
}

// The chunk and size SQL is PostgreSQL's, and so are the placeholders.
impl Cell {
    /// The chunk starting `offset` units into the value.
    fn chunk(&self, offset: u64) -> String {
        let column = quote::ident(&self.column);
        // Positions in SQL start at 1.
        let from = offset + 1;
        if self.binary {
            format!("substring({column} from {from} for {CHUNK_SIZE})")
        } else {
            format!("substr({column}::text, {from}, {CHUNK_SIZE})")
        }
    }

    /// The size of the whole value and its first chunk, in one statement.
    fn open_statement(&self) -> Dml {
        let column = quote::ident(&self.column);
        let size = if self.binary {
            format!("octet_length({column})")
        } else {
            format!("length({column}::text)")
        };
        let list = format!("{size}, {}", self.chunk(0));
        Dml::select_row(Engine::Postgres, &list, &self.table, &self.row)
    }

    fn chunk_statement(&self, offset: u64) -> Dml {
        Dml::select_row(
            Engine::Postgres,
            &self.chunk(offset),
            &self.table,
            &self.row,
        )
    }
}

impl ValuePanel {
    /// Opens the cell `column` of the row of `schema.table` that `row` names, on its own
    /// session, holding the first chunk of the value.
    pub async fn open(
        mut session: Box<dyn Session>,
        schema: &str,
        table: &str,
        row: RowId,
        column: &str,
    ) -> Result<Self, CoreError> {
        let details = session.describe_table(schema, table).await?;
        if details.columns.is_empty() {
            return Err(CoreError::TableNotFound(format!("{schema}.{table}")));
        }
        let info = details
            .columns
            .iter()
            .find(|c| c.name == column)
            .ok_or_else(|| CoreError::UnknownColumn(column.to_owned()))?;
        let cell = Cell {
            table: quote::qualified(schema, table),
            column: column.to_owned(),
            binary: info.type_name == "bytea",
            row,
        };
        let mut values = read_row(session.as_mut(), &cell.open_statement())
            .await?
            .into_iter();
        let (size, chunk) = (values.next().flatten(), values.next().flatten());
        let (size, content) = match (size, chunk) {
            (Some(size), Some(chunk)) => {
                let size = size.parse().map_err(|_| {
                    CoreError::UnexpectedResult(format!("the size of the value is `{size}`"))
                })?;
                let content = if cell.binary {
                    Content::Binary(bytes_of(&chunk)?)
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
            Content::Text(_) if self.size == 1 => "1 character".to_owned(),
            Content::Text(_) => format!("{} characters", self.size),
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
        let statement = self.cell.chunk_statement(self.loaded);
        let chunk = read_row(self.session.as_mut(), &statement)
            .await?
            .into_iter()
            .next()
            .flatten()
            .ok_or_else(changed)?;
        let expected = (self.size - self.loaded).min(CHUNK_SIZE);
        match &mut self.content {
            Content::Binary(held) => {
                let bytes = bytes_of(&chunk)?;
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

/// The bytes of a `bytea` as the driver gives it, in PostgreSQL's `\x` hex form.
fn bytes_of(text: &str) -> Result<Vec<u8>, CoreError> {
    let digit = |b: u8| char::from(b).to_digit(16);
    text.strip_prefix("\\x")
        .filter(|hex| hex.len() % 2 == 0)
        .and_then(|hex| {
            let (pairs, _) = hex.as_bytes().as_chunks::<2>();
            pairs
                .iter()
                .map(|&[high, low]| u8::try_from(digit(high)? << 4 | digit(low)?).ok())
                .collect()
        })
        .ok_or_else(|| CoreError::UnexpectedResult("a bytea value is not in hex form".to_owned()))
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
