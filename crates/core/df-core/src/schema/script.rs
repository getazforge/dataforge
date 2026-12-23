//! The confirmation of a change that takes several statements.

use std::ops::Range;

use df_sql::{Dialect, Statement};

use super::ConfirmAnswer;
use crate::query::{QueryTab, ScriptMode, ScriptRun, TxEnd};

/// The script the user is asked about.
#[derive(Debug)]
pub struct ScriptConfirmation {
    script: String,
    /// Set for MySQL: where each statement is in `script`, as it was built. Splitting
    /// the text again would cut inside a name in backticks that holds a `;` or a quote.
    mysql: Option<Vec<Range<usize>>>,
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
            mysql: None,
        }
    }

    /// [`Self::new`] for statements written in `dialect`.
    pub(super) fn written_in(
        dialect: Dialect,
        statements: impl IntoIterator<Item = String>,
    ) -> Self {
        if dialect != Dialect::MySql {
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
            mysql: Some(spans),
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
        let Some(spans) = self.mysql else {
            return Some(tab.run_script(&self.script, mode).await);
        };
        let statements: Vec<Statement<'_>> = spans
            .into_iter()
            .map(|span| Statement {
                text: &self.script[span.clone()],
                span,
            })
            .collect();
        let mut run = tab.run_statements(&self.script, &statements, mode).await;
        if matches!(run.transaction, Some(TxEnd::Committed | TxEnd::RolledBack)) {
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

    #[tokio::test]
    async fn sends_mysql_statements_as_built() {
        let config = ConnectionConfig {
            name: "mysql".to_owned(),
            engine: Engine::MySql,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: "shop".to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
        };
        let mut tab = QueryTab::new(Box::new(Scripted::default()), &config, TxMode::Auto);

        let run = ScriptConfirmation::create_table(Engine::MySql, &design())
            .expect("MySQL creates tables")
            .answer(ConfirmAnswer::Run, &mut tab)
            .await
            .expect("confirmed");

        let create = "create table `shop`.`a;b` (\n    `it's` int\n)";
        assert_eq!(tab.take_sent(), ["begin", create, "commit"]);
        assert!(run.transaction.is_none(), "{:?}", run.summary());
    }
}
