//! The confirmation of a change that takes several statements.

use super::ConfirmAnswer;
use crate::query::{QueryTab, ScriptMode, ScriptRun};

/// The script the user is asked about.
#[derive(Debug)]
pub struct ScriptConfirmation {
    script: String,
}

impl ScriptConfirmation {
    pub(super) fn new(statements: impl IntoIterator<Item = String>) -> Self {
        let script = statements
            .into_iter()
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
