//! Creating a table from its design: the table, then its indexes.

use df_sql::ddl::{self, TableDesign};

use super::ConfirmAnswer;
use crate::query::{QueryTab, ScriptMode, ScriptRun};

/// The confirmation of a new table: the script the user is asked about.
#[derive(Debug)]
pub struct CreateConfirmation {
    script: String,
}

impl CreateConfirmation {
    pub fn new(design: &TableDesign) -> Self {
        let indexes = design
            .indexes
            .iter()
            .map(|index| ddl::create_index(&design.schema, &design.table, index));
        let script = std::iter::once(ddl::create_table(design))
            .chain(indexes)
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n");
        Self { script }
    }

    pub fn script(&self) -> &str {
        &self.script
    }

    /// Runs the script shown, in `tab`, in one transaction, so a failing statement leaves
    /// nothing behind. With a transaction already open nothing runs: the user's work is
    /// not committed with it. `None` when the user cancelled: nothing was sent.
    pub async fn answer(self, answer: ConfirmAnswer, tab: &mut QueryTab) -> Option<ScriptRun> {
        match answer {
            ConfirmAnswer::Run => Some(
                tab.run_script(&self.script, ScriptMode::SingleTransaction)
                    .await,
            ),
            ConfirmAnswer::Cancel => None,
        }
    }
}
