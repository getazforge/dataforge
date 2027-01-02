//! The plan of a statement that is run for it, with the rows and times it really took.

use df_driver_api::Engine;
use df_sql::explain::{ExplainFormat, ExplainOptions};

use super::raw::{explain_sql, raw_plan};
use super::tree::{PlanNode, mariadb, mysql, postgres};
use crate::{CoreError, QueryTab};

/// A statement's plan: the server's text, and the same plan read as a tree or why it
/// could not be.
#[derive(Debug)]
pub struct Plan {
    pub text: String,
    pub tree: Result<PlanNode, CoreError>,
}

const JSON: ExplainOptions = ExplainOptions {
    costs: true,
    format: ExplainFormat::Json,
    analyze: true,
};

/// Whether [`analyzed_plan`] can be asked of `engine`.
pub fn can_analyze(engine: Engine) -> bool {
    matches!(engine, Engine::Postgres | Engine::MySql | Engine::MariaDb)
}

/// Runs `statement`, writes included, and returns its plan with the real figures. The
/// statement is sent once, so the text is the JSON the tree is read from. `engine` is the
/// one `tab` is connected to; one that [`can_analyze`] denies is refused before anything
/// is sent, and so is more than one statement.
pub async fn analyzed_plan(
    engine: Engine,
    tab: &mut QueryTab,
    statement: &str,
) -> Result<Plan, CoreError> {
    if engine == Engine::MySql {
        return of_mysql(tab, statement).await;
    }
    let text = raw_plan(engine, tab, statement, JSON).await?;
    let tree = match engine {
        Engine::MariaDb => mariadb::parse(&text),
        _ => postgres::parse(&text),
    };
    Ok(Plan { text, tree })
}

async fn of_mysql(tab: &mut QueryTab, statement: &str) -> Result<Plan, CoreError> {
    // A statement that cannot be explained is refused before the session is touched.
    explain_sql(Engine::MySql, statement, JSON)?;
    match mysql::json_version(tab).await {
        Ok(version) => {
            let text = mysql::json_plan(tab, statement, JSON, version).await?;
            let tree = mysql::parse(&text);
            Ok(Plan { text, tree })
        }
        // Without the version the server analyzes as text only.
        Err(error) => {
            let options = ExplainOptions {
                format: ExplainFormat::Text,
                ..JSON
            };
            let text = raw_plan(Engine::MySql, tab, statement, options).await?;
            Ok(Plan {
                text,
                tree: Err(error),
            })
        }
    }
}

#[cfg(test)]
mod tests;
