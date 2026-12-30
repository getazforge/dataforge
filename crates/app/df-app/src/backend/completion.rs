//! What the core offers at the caret of a console's text (DG-EDT-004).

use std::future::Future;

use df_core::completion::{Suggestion, complete, complete_documents};
use df_core::{CoreError, Explorer};
use df_driver_api::Engine;

use super::{Backend, BrowseCommand, Core, Reply, answer, get_or_open};

pub struct CompletionRequest {
    pub text: String,
    /// A byte offset of `text`.
    pub caret: usize,
    pub reply: Reply<Vec<Suggestion>>,
}

impl Backend {
    pub fn complete(
        &self,
        text: String,
        caret: usize,
    ) -> impl Future<Output = Result<Vec<Suggestion>, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Complete(CompletionRequest { text, caret, reply }))
    }
}

impl Core {
    /// Reads names from the explorer's cache, loading what it lacks.
    pub(super) async fn complete(&self, request: CompletionRequest) {
        let CompletionRequest { text, caret, reply } = request;
        answer(reply, self.suggestions(&text, caret).await);
    }

    async fn suggestions(&self, text: &str, caret: usize) -> Result<Vec<Suggestion>, CoreError> {
        let mut explorer = self.explorer.lock().await;
        // It comes with typing, which must not bring up a question for the password.
        let open = async { Ok(Explorer::new(self.session_without_asking().await?)) };
        let explorer = get_or_open(&mut explorer, open).await?;
        let config = self.config();
        if config.engine == Engine::MongoDb {
            let database = df_core::completion::database(&config);
            return complete_documents(text, caret, database, explorer).await;
        }
        // No current schema, as in the console's runs: a PostgreSQL tab cannot name the
        // one the server's search path gives it.
        complete(config.engine, text, caret, None, explorer).await
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::container;
    use super::*;

    #[tokio::test]
    #[ignore = "needs the dfaudit-pg-a container"]
    async fn a_live_server_completes_the_columns_of_an_alias() {
        let core = Core::new(container(Engine::Postgres, 55432));
        let text = "select c. from catalog.categories c";

        let suggestions = core.suggestions(text, "select c.".len()).await;

        let suggestions = suggestions.expect("the catalog is readable");
        let names: Vec<_> = suggestions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["id", "parent_id", "name", "description"]);
    }
}
