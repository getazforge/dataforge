//! What a console asks of its own session.

use std::future::Future;

use super::{Backend, Command, PlanReport, QueryCommand, RunReport, TxReport, TxRequest, tell};

impl Backend {
    /// Runs `sql` on the console's own session, stopping at the first failure.
    pub fn run(
        &self,
        console: u64,
        sql: &str,
    ) -> impl Future<Output = Result<RunReport, String>> + use<> {
        let sql = sql.to_owned();
        let answer = self.ask(move |reply| {
            Command::Query(QueryCommand::Run {
                console,
                sql,
                reply,
            })
        });
        let lost = self.lost.clone();
        async move {
            let answer = answer.await;
            if let Some(error) = answer
                .as_ref()
                .ok()
                .and_then(|report| report.run.first_error())
            {
                tell(&lost, error);
            }
            answer
        }
    }

    /// The plan of `sql` from the console's own session, after the runs sent before.
    pub fn explain(
        &self,
        console: u64,
        sql: &str,
    ) -> impl Future<Output = Result<PlanReport, String>> + use<> {
        let sql = sql.to_owned();
        self.ask(move |reply| {
            Command::Query(QueryCommand::Explain {
                console,
                sql,
                reply,
            })
        })
    }

    /// Acts on the console's transaction, after the runs sent before.
    pub fn transaction(
        &self,
        console: u64,
        request: TxRequest,
    ) -> impl Future<Output = Result<TxReport, String>> + use<> {
        self.ask(move |reply| {
            Command::Query(QueryCommand::Transaction {
                console,
                request,
                reply,
            })
        })
    }

    /// Cancels the console's running statement on the server; its result reports the
    /// cancel.
    pub fn stop(&self, console: u64) {
        self.send(Command::Query(QueryCommand::Stop(console)));
    }

    /// Ends the console's session, cancelling what it runs.
    pub fn close(&self, console: u64) {
        self.send(Command::Query(QueryCommand::Close(console)));
    }
}
