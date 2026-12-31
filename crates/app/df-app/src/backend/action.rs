//! What the explorer runs on its session for actions: the statements it confirms,
//! such as a drop, and the scripts that create or alter a table.

use df_core::{
    ConfirmAnswer, Confirmation, CoreError, QueryTab, ScriptConfirmation, TxEnd, TxMode,
};

use super::{Core, Opener, get_or_open, query};

impl Core {
    pub(super) async fn run_action(&self, confirmation: Confirmation) -> Result<(), CoreError> {
        let mut slot = self.action_tab.lock().await;
        let tab = get_or_open(&mut slot, self.open_action_tab()).await?;
        let result = confirmation.answer(ConfirmAnswer::Run, tab).await;
        // `answer` returns no result only for a cancel.
        let outcome = result.map_or(Ok(()), |result| result.outcome.map(drop));
        drop_if_failed(&mut slot, outcome)
    }

    pub(super) async fn run_script(
        &self,
        confirmation: ScriptConfirmation,
    ) -> Result<(), CoreError> {
        let mut slot = self.action_tab.lock().await;
        let tab = get_or_open(&mut slot, self.open_action_tab()).await?;
        let run = confirmation.answer(ConfirmAnswer::Run, tab).await;
        // `answer` returns no run only for a cancel.
        let outcome = run.map_or(Ok(()), |run| {
            let failed = run.statements.into_iter().find_map(|s| s.outcome.err());
            match (failed, run.transaction) {
                (Some(error), _) | (None, Some(TxEnd::Failed(error))) => Err(error),
                _ => Ok(()),
            }
        });
        drop_if_failed(&mut slot, outcome)
    }

    pub(super) async fn open_action_tab(&self) -> Result<QueryTab, CoreError> {
        let tab = QueryTab::new(
            self.session(Opener::Actions).await?,
            &self.config(),
            TxMode::Auto,
        );
        *query::lock(&self.action_canceller) = Some(tab.canceller());
        Ok(tab)
    }
}

/// A lost connection would otherwise fail every later action. No transaction outlives
/// an action, so none is lost with the session.
fn drop_if_failed(
    slot: &mut Option<QueryTab>,
    outcome: Result<(), CoreError>,
) -> Result<(), CoreError> {
    if outcome.is_err() {
        *slot = None;
    }
    outcome
}
