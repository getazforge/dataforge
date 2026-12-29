//! The explorer lists again what the console's DDL changed, once the change is there for
//! every session.

use df_core::ScriptRun;
use df_sql::affected::{Affected, affected};
use gpui_kit::*;

use super::ConsolePanel;
use crate::backend::RunReport;

#[cfg(test)]
mod tests;

impl ConsolePanel {
    /// `answer`, once the changes its statements made are known.
    pub(super) fn noting_changes(
        &self,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<RunReport, String>> + 'static {
        let this = cx.weak_entity();
        let mut cx = cx.to_async();
        let sql = self.takes_sql();
        async move {
            let answer = answer.await;
            if let Ok(report) = &answer
                && sql
            {
                // A closed console has no transaction left to wait for.
                let _ = this.update(&mut cx, |this, cx| {
                    this.changes.extend(changes(&report.run));
                    this.tell_changes(cx);
                });
            }
            answer
        }
    }

    /// Has the explorer follow the changes, unless they wait for the transaction to end.
    /// A rollback tells them too: MySQL commits each DDL statement whatever comes after.
    pub(super) fn tell_changes(&mut self, cx: &mut Context<Self>) {
        if self.tx_state.is_open() || self.changes.is_empty() {
            return;
        }
        let changes = std::mem::take(&mut self.changes);
        self.explorer
            .update(cx, |explorer, cx| explorer.follow_changes(&changes, cx));
    }
}

fn changes(run: &ScriptRun) -> impl Iterator<Item = Affected> {
    let done = run
        .statements
        .iter()
        .filter(|result| result.outcome.is_ok());
    done.filter_map(|result| affected(&result.sql))
}
