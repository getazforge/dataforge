//! The draft of a table that is on the server, filled from what the catalog says of it.

use std::sync::Arc;

use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, Engine, IndexDefinition, TableDefinition,
};
use df_sql::Dialect;
use df_sql::ddl::{check_condition, listed, mentions};

use super::{ColumnId, DraftCheck, DraftColumn, DraftForeignKey, DraftIndex, DraftKey, DraftPair};
use super::{OnServer, TableDraft, identity};
use crate::CoreError;
use crate::schema::dialect;

/// A table as it was read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Loaded {
    pub draft: TableDraft,
    /// What a column defined anew repeats.
    pub definition: TableDefinition,
}

impl TableDraft {
    /// The table `schema.name` of an `engine` server, to change it.
    pub fn of_table(
        engine: Engine,
        schema: &str,
        name: &str,
        definition: TableDefinition,
    ) -> Result<Self, CoreError> {
        let dialect = dialect::of(engine)?;
        let mut draft = Self {
            schema: schema.to_owned(),
            name: name.to_owned(),
            comment: definition.comment.clone().unwrap_or_default(),
            ..Self::default()
        };
        for column in &definition.columns {
            draft.read_column(dialect, column);
        }
        for constraint in &definition.constraints {
            draft.read_constraint(dialect, constraint);
        }
        // MySQL lists keys by name.
        draft.keys.sort_by_key(|key| !key.primary);
        for index in &definition.indexes {
            draft.read_index(dialect, index);
        }
        draft.loaded = Some(Arc::new(Loaded {
            draft: draft.clone(),
            definition,
        }));
        Ok(draft)
    }

    /// Whether the table is on the server.
    pub fn is_existing(&self) -> bool {
        self.loaded.is_some()
    }

    fn read_column(&mut self, dialect: Dialect, found: &ColumnDefinition) {
        let id = self.new_column_id();
        let (default, fixed_default) = match &found.default {
            ColumnDefault::None => (String::new(), false),
            ColumnDefault::Expression(expression) => (expression.clone(), false),
            // SQLite does not say what generates it.
            ColumnDefault::Generated { expression, .. } if expression.is_empty() => {
                ("generated".to_owned(), true)
            }
            ColumnDefault::Generated { expression, .. } => {
                (format!("generated ({expression})"), true)
            }
            // PostgreSQL's other way to number rows, which is not an identity to change.
            ColumnDefault::Identity { .. }
                if dialect == Dialect::Postgres && found.identity.is_none() =>
            {
                ("serial".to_owned(), true)
            }
            ColumnDefault::Identity { .. } => (String::new(), false),
        };
        self.columns.push(DraftColumn {
            id,
            name: found.name.clone(),
            data_type: found.type_name.clone(),
            not_null: found.not_null,
            default,
            identity: (!fixed_default).then(|| identity::read(found)).flatten(),
            fixed_default,
            comment: found.comment.clone().unwrap_or_default(),
        });
        // MariaDB keeps a column's check inside it, under the column's name.
        if let Some(condition) = &found.check {
            self.checks.push(DraftCheck {
                expression: condition.clone(),
                server: Some(OnServer {
                    name: found.name.clone(),
                    locked: None,
                }),
            });
        }
    }

    /// The ids of the columns called `names`; `None` when one of them is not the table's.
    fn ids(&self, names: &[String]) -> Option<Vec<ColumnId>> {
        names
            .iter()
            .map(|name| {
                let found = self.columns.iter().find(|column| column.name == *name);
                found.map(|column| column.id)
            })
            .collect()
    }

    fn read_constraint(&mut self, dialect: Dialect, found: &ConstraintDefinition) {
        let definition = found.definition.as_str();
        let starts = |words: &str| definition.starts_with(words);
        let on_server = |plain: bool| {
            Some(OnServer {
                name: found.name.clone(),
                locked: (!plain).then(|| definition.to_owned()),
            })
        };
        let primary = starts("PRIMARY KEY");
        // SQLite does not say how its keys are called, and MySQL calls every primary key
        // the same.
        let named = dialect != Dialect::Sqlite && !(primary && dialect == Dialect::MySql);
        let name = if named {
            found.name.clone()
        } else {
            String::new()
        };
        if primary || starts("UNIQUE") {
            let read = listed(dialect, definition);
            let columns = self.ids(&read.columns);
            self.keys.push(DraftKey {
                primary,
                name,
                server: on_server(read.plain && columns.is_some()),
                columns: columns.unwrap_or_default(),
            });
        } else if starts("FOREIGN KEY") {
            let read = listed(dialect, definition);
            let columns = self.ids(&read.columns);
            let (ref_schema, ref_table) = found.references.clone().unwrap_or_default();
            self.foreign_keys.push(DraftForeignKey {
                name,
                server: on_server(read.plain && columns.is_some()),
                pairs: columns
                    .unwrap_or_default()
                    .into_iter()
                    .zip(read.referenced_columns)
                    .map(|(column, target)| DraftPair {
                        column: Some(column),
                        target,
                    })
                    .collect(),
                ref_schema,
                ref_table,
                on_delete: read.on_delete,
                on_update: read.on_update,
            });
        } else {
            // A check, or a constraint only the server knows how to write.
            let condition = check_condition(dialect, definition);
            self.checks.push(DraftCheck {
                expression: condition.unwrap_or(definition).to_owned(),
                server: on_server(condition.is_some()),
            });
        }
    }

    fn read_index(&mut self, dialect: Dialect, found: &IndexDefinition) {
        let read = listed(dialect, &found.elements);
        let columns = self.ids(&read.columns);
        let usual = matches!(found.method.as_str(), "btree" | "nonclustered");
        let plain = read.plain && columns.is_some() && usual && found.comment.is_none();
        let uses =
            |column: &&DraftColumn| !plain && mentions(dialect, &found.elements, &column.name);
        let uses = self.columns.iter().filter(uses).map(|column| column.id);
        self.indexes.push(DraftIndex {
            uses: uses.collect(),
            name: found.name.clone(),
            unique: found.unique,
            columns: columns.unwrap_or_default(),
            server: Some(OnServer {
                name: found.name.clone(),
                locked: (!plain).then(|| format!("{} {}", found.method, found.elements)),
            }),
        });
    }
}
