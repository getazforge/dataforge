//! The confirmation of a change that takes several statements.

use std::ops::Range;

use df_sql::{Dialect, Statement};

use super::ConfirmAnswer;
use crate::query::{ParamValues, QueryTab, ScriptMode, ScriptRun, TxEnd};

#[derive(Debug)]
struct Built {
    dialect: Dialect,
    spans: Vec<Range<usize>>,
}

/// The script the user is asked about.
#[derive(Debug)]
pub struct ScriptConfirmation {
    script: String,
    /// Set for MySQL and SQL Server: where each statement is in `script`, as it was
    /// built. Splitting the text again would cut inside a name in backticks or brackets
    /// that holds a `;` or a quote.
    built: Option<Built>,
}

impl ScriptConfirmation {
    pub(crate) fn new(statements: impl IntoIterator<Item = String>) -> Self {
        let script = statements
            .into_iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            script,
            built: None,
        }
    }

    /// [`Self::new`] for statements written in `dialect`.
    pub(super) fn written_in(
        dialect: Dialect,
        statements: impl IntoIterator<Item = String>,
    ) -> Self {
        if matches!(dialect, Dialect::Postgres | Dialect::Sqlite) {
            return Self::new(statements);
        }
        let mut script = String::new();
        let mut spans = Vec::new();
        for statement in statements {
            if !script.is_empty() {
                script.push('\n');
            }
            let start = script.len();
            script.push_str(&statement);
            spans.push(start..script.len());
            script.push(';');
        }
        Self {
            script,
            built: Some(Built { dialect, spans }),
        }
    }

    pub fn script(&self) -> &str {
        &self.script
    }

    /// Runs the script shown, in `tab`, in one transaction, so a failing statement leaves
    /// nothing behind. With a transaction already open nothing runs: the user's work is
    /// not committed with it. `None` when the user cancelled: nothing was sent.
    ///
    /// MySQL commits each DDL statement on its own: the statements before a failing one
    /// stay, and the run does not say how a transaction ended.
    pub async fn answer(self, answer: ConfirmAnswer, tab: &mut QueryTab) -> Option<ScriptRun> {
        if answer == ConfirmAnswer::Cancel {
            return None;
        }
        let mode = ScriptMode::SingleTransaction;
        let Some(Built { dialect, spans }) = self.built else {
            return Some(tab.run_script(&self.script, mode).await);
        };
        let statements: Vec<Statement<'_>> = spans
            .into_iter()
            .map(|span| Statement {
                text: &self.script[span.clone()],
                span,
            })
            .collect();
        let no_values = ParamValues::new();
        let mut run = tab
            .run_statements(&self.script, &statements, &no_values, mode)
            .await;
        if dialect == Dialect::MySql
            && matches!(run.transaction, Some(TxEnd::Committed | TxEnd::RolledBack))
        {
            run.transaction = None;
        }
        Some(run)
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{ConnectionConfig, Engine, SslMode};

    use super::*;
    use crate::test_session::Scripted;
    use crate::{Column, TableDesign, TxMode};

    /// Names that PostgreSQL's lexing would read as a separator or an open string.
    fn design() -> TableDesign {
        TableDesign {
            schema: "shop".to_owned(),
            table: "a;b".to_owned(),
            columns: vec![Column {
                name: "it's".to_owned(),
                data_type: "int".to_owned(),
                not_null: false,
            }],
            ..TableDesign::default()
        }
    }

    #[test]
    fn shows_every_statement_terminated() {
        let confirmation =
            ScriptConfirmation::written_in(Dialect::MySql, ["a".to_owned(), "b".to_owned()]);
        assert_eq!(confirmation.script(), "a;\nb;");
    }

    /// A tab on a session of `engine` that runs nothing.
    fn tab(engine: Engine) -> QueryTab {
        let config = ConnectionConfig {
            name: "scripted".to_owned(),
            engine,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: "shop".to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        };
        QueryTab::new(Box::new(Scripted::default()), &config, TxMode::Auto)
    }

    #[tokio::test]
    async fn sends_mysql_statements_as_built() {
        let mut tab = tab(Engine::MySql);

        let run = ScriptConfirmation::create_table(Engine::MySql, &design())
            .expect("MySQL creates tables")
            .answer(ConfirmAnswer::Run, &mut tab)
            .await
            .expect("confirmed");

        let create = "create table `shop`.`a;b` (\n    `it's` int\n)";
        assert_eq!(tab.take_sent(), ["begin", create, "commit"]);
        assert!(run.transaction.is_none(), "{:?}", run.summary());
    }

    #[tokio::test]
    async fn sends_sql_server_statements_as_built_in_one_transaction() {
        let mut tab = tab(Engine::SqlServer);

        let run = ScriptConfirmation::create_table(Engine::SqlServer, &design())
            .expect("SQL Server creates tables")
            .answer(ConfirmAnswer::Run, &mut tab)
            .await
            .expect("confirmed");

        let create = "create table [shop].[a;b] (\n    [it's] int null\n)";
        // A T-SQL commit is followed by the question whether it ended the transaction.
        assert_eq!(
            tab.take_sent(),
            ["begin transaction", create, "commit", "select xact_state()"]
        );
        assert!(matches!(run.transaction, Some(TxEnd::Committed)));
    }
}
