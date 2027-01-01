//! The modify-table editor as opened from a node: changes stay pending until the user
//! applies their script or discards them.

use df_driver_api::Engine;

use super::{DiscardPrompt, Loss, Node};
use crate::CoreError;
use crate::schema::{Column, ScriptConfirmation, TableChange};

/// The name and type a new column starts with, until the user edits them.
const NEW_COLUMN_NAME: &str = "column_name";
const NEW_COLUMN_TYPE: &str = "integer";

#[derive(Debug)]
pub struct TableEdit {
    schema: String,
    table: String,
    changes: Vec<TableChange>,
}

impl TableEdit {
    pub(super) fn with_new_column(schema: &str, node: &Node) -> Self {
        let taken = |name: &str| node.columns.iter().any(|column| column.name == name);
        let mut name = NEW_COLUMN_NAME.to_owned();
        let mut suffix = 0;
        while taken(&name) {
            suffix += 1;
            name = format!("{NEW_COLUMN_NAME}_{suffix}");
        }
        Self {
            schema: schema.to_owned(),
            table: node.table.clone(),
            changes: vec![TableChange::AddColumn(Column {
                name,
                data_type: NEW_COLUMN_TYPE.to_owned(),
                not_null: false,
            })],
        }
    }

    pub fn schema(&self) -> &str {
        &self.schema
    }

    pub fn table(&self) -> &str {
        &self.table
    }

    pub fn changes(&self) -> &[TableChange] {
        &self.changes
    }

    /// What the user typed for the new column.
    pub fn set_column(&mut self, name: impl Into<String>, data_type: impl Into<String>) {
        self.changes = vec![TableChange::AddColumn(Column {
            name: name.into(),
            data_type: data_type.into(),
            not_null: false,
        })];
    }

    /// Applying goes through the same confirmation as any other table change.
    pub fn confirmation(&self, engine: Engine) -> Result<ScriptConfirmation, CoreError> {
        ScriptConfirmation::modify_table(engine, &self.schema, &self.table, &self.changes)
    }

    /// What Cancel asks first: the editor opens with a change pending, so there is always
    /// something to lose. Nothing is dropped until the caller drops the edit.
    pub fn cancel(&self) -> DiscardPrompt {
        DiscardPrompt {
            question: "Discard pending changes?",
            lost: self
                .changes
                .iter()
                .cloned()
                .map(Loss::TableChange)
                .collect(),
        }
    }
}
