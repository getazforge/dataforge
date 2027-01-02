//! What a card of the diagram shows, as the explorer reads it.

use std::collections::HashMap;

use df_driver_api::{TableDefinition, TableDetails};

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
