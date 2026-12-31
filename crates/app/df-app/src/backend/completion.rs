//! What the core offers at the caret of a console's text (DG-EDT-004).

use std::future::Future;

use df_core::completion::{Suggestion, complete, complete_documents};
use df_core::{CoreError, Explorer, home_schema};
use df_driver_api::Engine;

use super::{Backend, BrowseCommand, Core, Opener, Reply, answer, get_or_open};

pub struct CompletionRequest {
    /// The console that asks.
    pub console: u64,
    /// The one its session is in, as the core thread knows it.
    pub(super) current_schema: Option<String>,
    pub text: String,
    /// A byte offset of `text`.
    pub caret: usize,
    pub reply: Reply<Vec<Suggestion>>,
}

impl Backend {
    pub fn complete(
        &self,
        console: u64,
        text: String,
        caret: usize,
    ) -> impl Future<Output = Result<Vec<Suggestion>, String>> + use<> {
        self.browse(move |reply| {
            BrowseCommand::Complete(CompletionRequest {
                console,
                current_schema: None,
                text,
                caret,
                reply,
            })
        })
    }
}

impl Core {
    /// Reads names from the explorer's cache, loading what it lacks.
    pub(super) async fn complete(&self, request: CompletionRequest) {
        let CompletionRequest {
            current_schema,
            text,
            caret,
            reply,
            ..
        } = request;
        answer(reply, self.suggestions(&text, caret, current_schema).await);
    }

    async fn suggestions(
        &self,
        text: &str,
        caret: usize,
        current_schema: Option<String>,
    ) -> Result<Vec<Suggestion>, CoreError> {
        let mut explorer = self.explorer.lock().await;
        // It comes with typing, which must not bring up a question for the password.
        let open = async {
            Ok(Explorer::new(
                self.session_without_asking(Opener::Explorer).await?,
            ))
        };
        let explorer = get_or_open(&mut explorer, open).await?;
        let config = self.config();
        if config.engine == Engine::MongoDb {
            let database = df_core::completion::database(&config);
            return complete_documents(text, caret, database, explorer).await;
        }
        // A PostgreSQL tab cannot name the one the server's search path gives it.
        let current = current_schema.or_else(|| home_schema(&config));
        complete(config.engine, text, caret, current.as_deref(), explorer).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use df_core::ParamValues;
    use tokio::sync::oneshot;

    use super::super::tests::container;
    use super::super::{QueryCommand, query::QuerySessions};
    use super::*;

    #[tokio::test]
    #[ignore = "needs the dfaudit-pg-a container"]
    async fn a_live_server_completes_the_columns_of_an_alias() {
        let core = Core::new(container(Engine::Postgres, 55432));
        let text = "select c. from catalog.categories c";

        let suggestions = core.suggestions(text, "select c.".len(), None).await;

        let suggestions = suggestions.expect("the catalog is readable");
        let names: Vec<_> = suggestions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["id", "parent_id", "name", "description"]);
    }

    #[tokio::test]
    #[ignore = "needs the dfaudit-mysql container"]
    async fn a_live_console_completes_from_the_database_it_switched_to() {
        let mut source = container(Engine::MySql, 53306);
        // No database of its own: only the console's `use` can name one.
        source.saved.profile.config.database.clear();
        let core = Arc::new(Core::new(source));
        let mut queries = QuerySessions::new(core.clone());
        let (reply, ran) = oneshot::channel();
        queries.handle(QueryCommand::Run {
            console: 1,
            sql: "use shop".to_owned(),
            values: ParamValues::default(),
            reply,
        });
        ran.await.expect("answered").expect("runs");

        let current = queries.current_schema(1);
        let suggestions = core.suggestions("select * from ", 14, current).await;

        let suggestions = suggestions.expect("the catalog is readable");
        let bare = suggestions.iter().filter(|s| s.insert == s.name).count();
        assert!(bare > 0, "{suggestions:?}");
    }
}
