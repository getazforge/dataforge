//! The statements the explorer confirms, such as a drop.

use df_core::{ConfirmAnswer, Confirmation, CoreError, QueryTab, TxMode};

use super::{Core, query};

impl Core {
    pub(super) async fn run_action(&self, confirmation: Confirmation) -> Result<(), CoreError> {
        let mut slot = self.action_tab.lock().await;
        let tab = match &mut *slot {
            Some(tab) => tab,
            None => {
                let tab = QueryTab::new(self.session().await?, &self.profile.config, TxMode::Auto);
                *query::lock(&self.action_canceller) = Some(tab.canceller());
                slot.insert(tab)
            }
        };
        let result = confirmation.answer(ConfirmAnswer::Run, tab).await;
        // `answer` returns no result only for a cancel.
        let outcome = result.map_or(Ok(()), |result| result.outcome.map(drop));
        // A lost connection would otherwise fail every later action. In auto commit
        // there is no transaction to lose with the session.
        if outcome.is_err() {
            *slot = None;
        }
        outcome
    }
}
