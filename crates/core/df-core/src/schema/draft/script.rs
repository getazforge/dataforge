//! The script that creates or changes the table of a draft, and what the draft still
//! lacks.

use df_driver_api::{DriverError, Engine};
use df_sql::Dialect;
use df_sql::ddl::{self, Column, ForeignKey, Index, TableDesign, TableKey, mssql, mysql};

use super::{
    DraftColumn, DraftForeignKey, DraftIndex, DraftKey, OnServer, Part, TableDraft, identity,
};
use crate::CoreError;
use crate::schema::{ScriptConfirmation, create, dialect};

/// A field of a form of the designer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Type,
    Columns,
    /// The table a foreign key points at.
    Target,
    /// The column of a foreign key's pair, by the pair's position.
    PairColumn(usize),
    PairTarget(usize),
    Expression,
    /// The numbers of an identity column.
    Start,
    Step,
    Minimum,
    Maximum,
}

/// A field that keeps the table from being created: it is blank, or its name is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Problem {
    /// `None` for the table itself.
    pub part: Option<Part>,
    pub position: usize,
    pub field: Field,
}

impl TableDraft {
    pub fn problems(&self) -> Vec<Problem> {
        let blank = |text: &str| text.trim().is_empty();
        let mut problems = Vec::new();
        let mut check = |wrong: bool, part, position, field| {
            if wrong {
                problems.push(Problem {
                    part,
                    position,
                    field,
                });
            }
        };
        check(blank(&self.name), None, 0, Field::Name);
        let unused = self.columns.iter().all(|column| self.is_unused(column));
        check(unused, None, 0, Field::Columns);
        for (at, column) in self.columns.iter().enumerate() {
            if self.is_unused(column) {
                continue;
            }
            let part = Some(Part::Column);
            let taken = self.columns[..at]
                .iter()
                .any(|other| other.name == column.name);
            check(blank(&column.name) || taken, part, at, Field::Name);
            // SQLite has columns without a type.
            let untouched = self.original_column(column.id) == Some(column);
            check(
                blank(&column.data_type) && !untouched,
                part,
                at,
                Field::Type,
            );
            for field in identity::wrong_numbers(column) {
                check(true, part, at, field);
            }
        }
        let locked = |server: &Option<OnServer>| {
            server
                .as_ref()
                .is_some_and(|server| server.locked.is_some())
        };
        for (at, key) in self.keys.iter().enumerate() {
            let empty = key.columns.is_empty() && !locked(&key.server);
            let taken = taken(&key.name, self.keys[..at].iter().map(|key| &key.name));
            check(taken, Some(Part::Key), at, Field::Name);
            check(empty, Some(Part::Key), at, Field::Columns);
        }
        for (at, key) in self.foreign_keys.iter().enumerate() {
            if locked(&key.server) {
                continue;
            }
            let part = Some(Part::ForeignKey);
            let before = self.foreign_keys[..at].iter().map(|key| &key.name);
            check(taken(&key.name, before), part, at, Field::Name);
            check(blank(&key.ref_table), part, at, Field::Target);
            check(key.pairs.is_empty(), part, at, Field::Columns);
            for (ix, pair) in key.pairs.iter().enumerate() {
                check(pair.column.is_none(), part, at, Field::PairColumn(ix));
                check(blank(&pair.target), part, at, Field::PairTarget(ix));
            }
        }
        for (at, index) in self.indexes.iter().enumerate() {
            let part = Some(Part::Index);
            let name = self.index_name(index);
            let taken = self.indexes[..at]
                .iter()
                .any(|other| self.index_name(other) == name);
            check(taken, part, at, Field::Name);
            let empty = index.columns.is_empty() && !locked(&index.server);
            check(empty, part, at, Field::Columns);
        }
        for (at, found) in self.checks.iter().enumerate() {
            let part = Some(Part::Check);
            check(blank(&found.expression), part, at, Field::Expression);
        }
        problems
    }

    /// The field the server refused the [script](Self::script) of a new table for: its
    /// name when that is taken, or the type of the column the error points at. `None`
    /// when the server does not say.
    pub fn refused(&self, engine: Engine, error: &DriverError) -> Option<Problem> {
        let taken = match engine {
            Engine::Postgres => matches!(error.code.as_deref(), Some("42P07" | "42710")),
            Engine::MySql | Engine::MariaDb => error.code.as_deref() == Some("1050"),
            Engine::SqlServer => error.code.as_deref() == Some("2714"),
            Engine::Sqlite => error.message.ends_with("already exists"),
            _ => false,
        };
        if taken {
            return Some(Problem {
                part: None,
                position: 0,
                field: Field::Name,
            });
        }
        let position = match engine {
            // `Column, parameter, or variable #2: Cannot find data type nope.`
            Engine::SqlServer => {
                let (_, after) = error.message.split_once('#')?;
                let digits = after.split(|c: char| !c.is_ascii_digit()).next()?;
                digits.parse::<usize>().ok()?.checked_sub(1)?
            }
            // `Unknown data type: 'nope'`
            Engine::MariaDb if error.code.as_deref() == Some("4161") => {
                let (_, name) = error.message.split_once('\'')?;
                let name = name.strip_suffix('\'')?;
                let named = |c: &DraftColumn| c.data_type.trim_start().starts_with(name);
                self.columns.iter().position(named)?
            }
            // Each column has a line of its own, after the table's.
            _ => {
                let script = self.script(engine).ok()?;
                let before = usize::try_from(error.position?).ok()?.checked_sub(1)?;
                let before = script.script().chars().take(before);
                let line = before.filter(|&c| c == '\n').count();
                let whole = |text: &str| !text.contains('\n');
                let mut columns = self.columns.iter();
                if !whole(&self.name) || !columns.all(|column| whole(&column.name)) {
                    return None;
                }
                line.checked_sub(1)?
            }
        };
        (position < self.columns.len()).then_some(Problem {
            part: Some(Part::Column),
            position,
            field: Field::Type,
        })
    }

    /// The script that creates the table, or for one of the server changes it, or why
    /// the engine takes none. What is still blank is left blank in it: it is worth
    /// running only without [problems](Self::problems).
    pub fn script(&self, engine: Engine) -> Result<ScriptConfirmation, CoreError> {
        let dialect = dialect::of(engine)?;
        if let Some(loaded) = &self.loaded {
            return ScriptConfirmation::modify_table_with(
                engine,
                &loaded.definition,
                &self.schema,
                &self.name,
                &self.changes(engine),
            );
        }
        let mut design = self.design(dialect);
        if dialect == Dialect::Sqlite {
            self.declare_autoincrement(&mut design);
        }
        let comment = Some(self.comment.as_str()).filter(|comment| !comment.is_empty());
        let mut statements = create::table_statements(dialect, &design, comment);
        statements.extend(self.comments(dialect));
        Ok(ScriptConfirmation::written_in(dialect, statements))
    }

    fn design(&self, dialect: Dialect) -> TableDesign {
        let primary_key = self.keys.iter().find(|key| key.primary);
        let unique_keys = self.keys.iter().filter(|key| !key.primary);
        TableDesign {
            schema: self.schema.clone(),
            table: self.name.clone(),
            columns: self
                .columns
                .iter()
                .filter(|column| !self.is_unused(column))
                .map(|column| declared(column, dialect))
                .collect(),
            primary_key: primary_key
                .map(|key| self.built_key(key))
                .unwrap_or_default(),
            unique_keys: unique_keys.map(|key| self.built_key(key)).collect(),
            foreign_keys: self
                .foreign_keys
                .iter()
                .map(|key| self.built_foreign_key(key))
                .collect(),
            checks: self
                .checks
                .iter()
                .map(|check| check.expression.clone())
                .collect(),
            indexes: self
                .indexes
                .iter()
                .map(|index| self.built_index(index))
                .collect(),
            constraints: Vec::new(),
        }
    }

    /// The key as the builders take it.
    pub(super) fn built_key(&self, key: &DraftKey) -> TableKey {
        TableKey {
            name: key.name.trim().to_owned(),
            columns: self.column_names(&key.columns),
        }
    }

    /// The foreign key as the builders take it.
    pub(super) fn built_foreign_key(&self, key: &DraftForeignKey) -> ForeignKey {
        let targets = key.pairs.iter().map(|pair| pair.target.clone());
        ForeignKey {
            name: key.name.trim().to_owned(),
            columns: self.column_names(&key.columns()),
            ref_schema: key.ref_schema.clone(),
            ref_table: key.ref_table.clone(),
            ref_columns: targets.filter(|target| !target.is_empty()).collect(),
            on_delete: key.on_delete,
            on_update: key.on_update,
        }
    }

    /// The index as the builders take it.
    pub(super) fn built_index(&self, index: &DraftIndex) -> Index {
        Index {
            name: self.index_name(index),
            columns: self.column_names(&index.columns),
            unique: index.unique,
        }
    }

    /// The statements that comment the table and its columns, on the engines that do not
    /// take comments inside `create table`. SQLite has none.
    fn comments(&self, dialect: Dialect) -> Vec<String> {
        let (schema, table) = (self.schema.as_str(), self.name.as_str());
        let columns = self
            .columns
            .iter()
            .map(|column| (Some(column.name.as_str()), column.comment.as_str()));
        std::iter::once((None, self.comment.as_str()))
            .chain(columns)
            .filter(|(_, comment)| !comment.is_empty())
            .filter_map(|(column, comment)| match (dialect, column) {
                (Dialect::Postgres, None) => Some(ddl::comment_on_table(schema, table, comment)),
                (Dialect::Postgres, Some(column)) => {
                    Some(ddl::comment_on_column(schema, table, column, comment))
                }
                (Dialect::SqlServer, column) => {
                    Some(mssql::add_comment(schema, table, column, comment))
                }
                (Dialect::MySql | Dialect::Sqlite, _) => None,
            })
            .collect()
    }
}

/// Whether one of `others` has the name. A blank one is no name: the server makes it up.
fn taken<'a>(name: &str, mut others: impl Iterator<Item = &'a String>) -> bool {
    let name = name.trim();
    !name.is_empty() && others.any(|other| other.trim() == name)
}

/// The column as the builders take it, with its default, and on MySQL its comment.
pub(super) fn declared(column: &DraftColumn, dialect: Dialect) -> Column {
    let default = Some(column.default.trim()).filter(|default| !default.is_empty());
    if dialect == Dialect::MySql {
        let attributes = mysql::ColumnAttributes {
            not_null: column.not_null,
            value: match default {
                _ if column.identity.is_some() => mysql::ColumnValue::AutoIncrement,
                Some(default) => mysql::ColumnValue::Default(default.to_owned()),
                None => mysql::ColumnValue::Unset,
            },
            comment: Some(column.comment.clone()).filter(|comment| !comment.is_empty()),
            ..mysql::ColumnAttributes::default()
        };
        return mysql::column(&column.name, &column.data_type, &attributes);
    }
    let mut data_type = column.data_type.clone();
    if let Some(default) = default {
        data_type = format!("{data_type} default {default}");
    }
    let clause = column.identity.as_ref().and_then(|identity| match dialect {
        Dialect::Postgres => Some(ddl::identity_clause(identity)),
        Dialect::SqlServer => Some(mssql::identity_clause(identity)),
        // SQLite's goes with the table's primary key.
        Dialect::Sqlite | Dialect::MySql => None,
    });
    if let Some(clause) = clause {
        data_type = format!("{data_type} {clause}");
    }
    Column {
        name: column.name.clone(),
        data_type,
        not_null: column.not_null,
    }
}
