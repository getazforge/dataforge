//! The script that creates the table of a draft, and what the draft still lacks.

use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::ddl::{self, Column, ForeignKey, Index, TableDesign, mysql};

use super::{DraftColumn, Part, TableDraft};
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
    TargetColumns,
    Expression,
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
            check(blank(&column.data_type), part, at, Field::Type);
        }
        for (at, key) in self.keys.iter().enumerate() {
            check(key.columns.is_empty(), Some(Part::Key), at, Field::Columns);
        }
        for (at, key) in self.foreign_keys.iter().enumerate() {
            let part = Some(Part::ForeignKey);
            check(key.columns.is_empty(), part, at, Field::Columns);
            check(blank(&key.ref_table), part, at, Field::Target);
            let unpaired = key.ref_columns.is_empty() || key.ref_columns.len() != key.columns.len();
            check(unpaired, part, at, Field::TargetColumns);
        }
        for (at, index) in self.indexes.iter().enumerate() {
            let part = Some(Part::Index);
            let name = self.index_name(index);
            let taken = self.indexes[..at]
                .iter()
                .any(|other| self.index_name(other) == name);
            check(taken, part, at, Field::Name);
            check(index.columns.is_empty(), part, at, Field::Columns);
        }
        for (at, expression) in self.checks.iter().enumerate() {
            check(blank(expression), Some(Part::Check), at, Field::Expression);
        }
        problems
    }

    /// The script that creates the table, or why the engine takes none. What is still
    /// blank is left blank in it: it is worth running only without
    /// [problems](Self::problems).
    pub fn script(&self, engine: Engine) -> Result<ScriptConfirmation, CoreError> {
        let dialect = dialect::of(engine)?;
        let design = self.design(dialect);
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
                .map(|key| self.column_names(&key.columns))
                .unwrap_or_default(),
            unique_keys: unique_keys
                .map(|key| self.column_names(&key.columns))
                .collect(),
            foreign_keys: self
                .foreign_keys
                .iter()
                .map(|key| ForeignKey {
                    columns: self.column_names(&key.columns),
                    ref_schema: key.ref_schema.clone(),
                    ref_table: key.ref_table.clone(),
                    ref_columns: key.ref_columns.clone(),
                })
                .collect(),
            checks: self.checks.clone(),
            indexes: self
                .indexes
                .iter()
                .map(|index| Index {
                    name: self.index_name(index),
                    columns: self.column_names(&index.columns),
                    unique: index.unique,
                })
                .collect(),
            constraints: Vec::new(),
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
                    Some(ddl::mssql::add_comment(schema, table, column, comment))
                }
                (Dialect::MySql | Dialect::Sqlite, _) => None,
            })
            .collect()
    }
}

/// The column as the builders take it, with its default, and on MySQL its comment.
fn declared(column: &DraftColumn, dialect: Dialect) -> Column {
    let default = Some(column.default.trim()).filter(|default| !default.is_empty());
    if dialect == Dialect::MySql {
        let attributes = mysql::ColumnAttributes {
            not_null: column.not_null,
            value: default.map_or(mysql::ColumnValue::Unset, |default| {
                mysql::ColumnValue::Default(default.to_owned())
            }),
            comment: Some(column.comment.clone()).filter(|comment| !comment.is_empty()),
            ..mysql::ColumnAttributes::default()
        };
        return mysql::column(&column.name, &column.data_type, &attributes);
    }
    let mut data_type = column.data_type.clone();
    if let Some(default) = default {
        data_type = format!("{data_type} default {default}");
    }
    Column {
        name: column.name.clone(),
        data_type,
        not_null: column.not_null,
    }
}
