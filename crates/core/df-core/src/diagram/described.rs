//! What a card of the diagram shows, as the explorer reads it.

use std::collections::HashMap;

use df_driver_api::{ColumnInfo, ForeignKey, KeyInfo, TableDefinition, TableDetails};
use df_sql::Dialect;
use df_sql::ddl::listed;

use crate::{CoreError, Explorer, ObjectKind};

/// A table or a view, with its columns.
#[derive(Debug)]
pub struct Described {
    pub name: String,
    pub kind: ObjectKind,
    pub details: TableDetails,
    pub comments: Comments,
}

/// Empty where the engine has no comments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comments {
    /// Of the table or the view.
    pub own: Option<String>,
    /// By the name of the column.
    pub columns: HashMap<String, String>,
}

impl From<TableDefinition> for Comments {
    fn from(definition: TableDefinition) -> Self {
        let columns = definition.columns.into_iter();
        Self {
            own: definition.comment,
            columns: columns
                .filter_map(|column| Some((column.name, column.comment?)))
                .collect(),
        }
    }
}

impl Comments {
    /// Empty when the definition cannot be read, as a card is worth showing without them:
    /// not every driver reads definitions, nor the one of every object.
    pub(super) async fn read(explorer: &mut Explorer, schema: &str, name: &str) -> Self {
        let definition = explorer.definition(schema, name).await;
        definition.map(Self::from).unwrap_or_default()
    }
}

/// What a card shows of a table: its columns, its primary key and its foreign keys. The rest
/// of the details is left empty, the labels of an enum among it. `None` when the definition
/// does not say all of it as the explorer's read of the table does.
pub(super) fn shown(definition: &TableDefinition) -> Option<TableDetails> {
    // A partition's definition is only what it adds to its parent's.
    if definition.partition_of.is_some() {
        return None;
    }
    let mut details = TableDetails::default();
    for column in &definition.columns {
        // MySQL's has the reference system after the type.
        if column.type_name.is_empty() || column.type_name.contains(" srid ") {
            return None;
        }
        details.columns.push(ColumnInfo {
            name: column.name.clone(),
            type_name: column.type_name.clone(),
            nullable: !column.not_null,
            enum_labels: Vec::new(),
        });
    }
    let has = |name: &String| details.columns.iter().any(|column| column.name == *name);
    for constraint in &definition.constraints {
        let primary = constraint.definition.starts_with("PRIMARY KEY");
        if !primary && constraint.references.is_none() {
            continue;
        }
        // SQLite takes the quotes of every engine.
        let read = listed(Dialect::Sqlite, &constraint.definition);
        if read.columns.is_empty() || !read.columns.iter().all(has) {
            return None;
        }
        let (name, columns) = (constraint.name.clone(), read.columns);
        match &constraint.references {
            Some((schema, table)) => details.foreign_keys.push(ForeignKey {
                name,
                columns,
                referenced_schema: schema.clone(),
                referenced_table: table.clone(),
                referenced_columns: read.referenced_columns,
            }),
            None => details.keys.push(KeyInfo {
                name,
                columns,
                primary: true,
            }),
        }
    }
    // Only SQLite has a primary key that may be null, and the definition does not say
    // which one is the rowid, which may not.
    let key = details.primary_key();
    let in_key = |column: &ColumnInfo| key.is_some_and(|key| key.columns.contains(&column.name));
    let complete = !details.columns.iter().any(|it| it.nullable && in_key(it));
    complete.then_some(details)
}

impl Described {
    pub fn table(name: impl Into<String>, details: TableDetails) -> Self {
        Self {
            name: name.into(),
            kind: ObjectKind::Table,
            details,
            comments: Comments::default(),
        }
    }

    pub async fn read(
        explorer: &mut Explorer,
        schema: &str,
        name: String,
        kind: ObjectKind,
    ) -> Result<Self, CoreError> {
        let details = explorer.table(schema, &name).await?.clone();
        Ok(Self {
            comments: Comments::read(explorer, schema, &name).await,
            name,
            kind,
            details,
        })
    }
}
