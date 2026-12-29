//! Runs one case: setup, operation, checks, and teardown even when something failed.

use crate::case::Case;
use crate::check;
use crate::env::{
    Env, MARIADB_ENGINE, MARIADB_OPS, MONGODB_ENGINE, MONGODB_OPS, MSSQL_ENGINE, MSSQL_OPS,
    MYSQL_ENGINE, MYSQL_OPS, NO_ENGINE, REDIS_ENGINE, REDIS_OPS, SQLITE_ENGINE, SQLITE_OPS,
    SUPPORTED_ENGINES, SqliteCase, mssql_skipped,
};
use crate::ops::{self, OpError, Params};

#[derive(Debug)]
pub enum Verdict {
    Pass { notes: Vec<String> },
    Fail { reasons: Vec<String> },
    Pending { reason: String },
}

pub async fn run_case(env: &Env, case: &Case) -> Verdict {
    if !SUPPORTED_ENGINES.contains(&case.engine.as_str()) {
        return Verdict::Pending {
            reason: format!("engine `{}` is not supported yet", case.engine),
        };
    }
    if let Some(engine) = unsupported_on(case) {
        return Verdict::Pending {
            reason: format!(
                "operation `{}` is not supported on {engine} yet",
                case.action.op
            ),
        };
    }
    if case.engine == MSSQL_ENGINE && mssql_skipped() {
        return Verdict::Pending {
            reason: "SQL Server is skipped in this run".to_owned(),
        };
    }
    // Before anything runs: setup, teardown and state queries would all reach the
    // default PostgreSQL source.
    if let Some(reason) = database_use_without_engine(case) {
        return Verdict::Fail {
            reasons: vec![reason],
        };
    }
    // Lives to the end of the case: dropping a SQLite one removes the database file.
    let own = match own_env(env, case).await {
        Ok(own) => own,
        Err(err) => {
            return Verdict::Fail {
                reasons: vec![format!("setup failed: {err:#}")],
            };
        }
    };
    let env = match &own {
        Some(OwnEnv::Server(env)) => env,
        Some(OwnEnv::Sqlite(file)) => &file.env,
        None => env,
    };
    let mut verdict = setup_and_run(env, case).await;
    for statement in &case.teardown {
        if let Err(err) = env.native.batch(statement).await {
            let reason = format!("teardown failed: {err:#}");
            match &mut verdict {
                Verdict::Fail { reasons } => reasons.push(reason),
                _ => {
                    verdict = Verdict::Fail {
                        reasons: vec![reason],
                    }
                }
            }
        }
    }
    verdict
}

/// Whether the run reaches the MySQL server, so that it is started only then.
pub fn needs_mysql(case: &Case) -> bool {
    needs(case, MYSQL_ENGINE)
}

/// Whether the run reaches the MariaDB server.
pub fn needs_mariadb(case: &Case) -> bool {
    needs(case, MARIADB_ENGINE)
}

/// Whether the run reaches SQL Server, unless it is skipped.
pub fn needs_mssql(case: &Case) -> bool {
    needs(case, MSSQL_ENGINE)
}

/// Whether the run reaches Redis.
pub fn needs_redis(case: &Case) -> bool {
    needs(case, REDIS_ENGINE)
}

/// Whether the run reaches MongoDB.
pub fn needs_mongodb(case: &Case) -> bool {
    needs(case, MONGODB_ENGINE)
}

fn needs(case: &Case, engine: &str) -> bool {
    match case.action.op.as_str() {
        // Proves every bundled driver.
        "list_drivers" => true,
        "open_connections" => Params::new(&case.action.params)
            .strings("engines")
            .is_ok_and(|engines| engines.contains(&engine)),
        _ => case.engine == engine && unsupported_on(case).is_none(),
    }
}

/// The name of the case's engine when its operation does not work there yet.
fn unsupported_on(case: &Case) -> Option<&'static str> {
    let (name, ops) = match case.engine.as_str() {
        MYSQL_ENGINE => ("MySQL", MYSQL_OPS),
        MARIADB_ENGINE => ("MariaDB", MARIADB_OPS),
        MSSQL_ENGINE => ("SQL Server", MSSQL_OPS),
        SQLITE_ENGINE => ("SQLite", SQLITE_OPS),
        REDIS_ENGINE => ("Redis", REDIS_OPS),
        MONGODB_ENGINE => ("MongoDB", MONGODB_OPS),
        _ => return None,
    };
    (!ops.contains(&case.action.op.as_str())).then_some(name)
}

/// A case's environment when it is not the shared PostgreSQL one.
enum OwnEnv {
    /// MySQL, MariaDB, SQL Server, Redis or MongoDB.
    Server(Env),
    Sqlite(SqliteCase),
}

async fn own_env(env: &Env, case: &Case) -> anyhow::Result<Option<OwnEnv>> {
    Ok(match case.engine.as_str() {
        MYSQL_ENGINE => Some(OwnEnv::Server(env.mysql_case().await?)),
        MARIADB_ENGINE => Some(OwnEnv::Server(env.mariadb_case().await?)),
        MSSQL_ENGINE => Some(OwnEnv::Server(env.mssql_case().await?)),
        REDIS_ENGINE => Some(OwnEnv::Server(env.redis_case().await?)),
        MONGODB_ENGINE => Some(OwnEnv::Server(env.mongodb_case().await?)),
        SQLITE_ENGINE => Some(OwnEnv::Sqlite(env.sqlite_case(&case.id)?)),
        _ => None,
    })
}

/// Why an engine-less case cannot run as written: it declares a step that needs a
/// database.
fn database_use_without_engine(case: &Case) -> Option<String> {
    if case.engine != NO_ENGINE {
        return None;
    }
    let declared: Vec<&str> = [
        ("setup", !case.setup.is_empty()),
        ("teardown", !case.teardown.is_empty()),
        ("expect.state", !case.expect.state.is_empty()),
    ]
    .into_iter()
    .filter_map(|(step, present)| present.then_some(step))
    .collect();
    (!declared.is_empty()).then(|| {
        format!(
            "a case with engine `{NO_ENGINE}` cannot declare {}",
            declared.join(", ")
        )
    })
}

async fn setup_and_run(env: &Env, case: &Case) -> Verdict {
    for statement in &case.setup {
        if let Err(err) = env.native.batch(statement).await {
            return Verdict::Fail {
                reasons: vec![format!("setup failed: {err:#}")],
            };
        }
    }
    let outcome = match ops::run(env, case).await {
        Ok(outcome) => outcome,
        Err(OpError::Pending(reason)) => return Verdict::Pending { reason },
        Err(OpError::Failed(err)) => {
            return Verdict::Fail {
                reasons: vec![format!("operation failed: {err:#}")],
            };
        }
    };
    let notes = check::limit_lines(case, &outcome);
    match check::findings(env, case, outcome).await {
        Ok(found) if !found.failures.is_empty() => Verdict::Fail {
            reasons: [found.failures, found.unchecked].concat(),
        },
        Ok(found) if !found.unchecked.is_empty() => Verdict::Pending {
            reason: found.unchecked.join("; "),
        },
        Ok(_) => Verdict::Pass { notes },
        Err(err) => Verdict::Fail {
            reasons: vec![format!("checking failed: {err:#}")],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        database_use_without_engine, needs_mariadb, needs_mongodb, needs_mssql, needs_mysql,
        needs_redis,
    };
    use crate::case::Case;

    fn case(engine: &str, extra: &str) -> Case {
        let yaml = format!(
            "{{id: X, parity_row: X, kind: parity, engine: {engine}, title: X, \
             action: {{op: x}}, {extra}}}"
        );
        serde_yaml::from_str(&yaml).expect("a well-formed case")
    }

    #[test]
    fn engineless_case_cannot_reach_a_database() {
        let state = "expect: {state: [{query: select 1, rows: [[1]]}]}";
        for (extra, step) in [
            ("setup: [select 1], expect: {}", "setup"),
            ("teardown: [select 1], expect: {}", "teardown"),
            (state, "expect.state"),
        ] {
            let reason = database_use_without_engine(&case("none", extra));
            assert!(reason.is_some_and(|r| r.ends_with(step)), "{step}");
        }
        assert_eq!(
            database_use_without_engine(&case("none", "expect: {}")),
            None
        );
        assert_eq!(database_use_without_engine(&case("postgres", state)), None);
    }

    #[test]
    fn mysql_is_needed_only_by_cases_that_reach_it() {
        let needs = |engine: &str, op: &str| {
            let mut case = case(engine, "expect: {}");
            case.action.op = op.to_owned();
            needs_mysql(&case)
        };
        assert!(needs("mysql", "connect"));
        assert!(needs("none", "list_drivers"));
        assert!(!needs("mysql", "export"), "pending, so never run");
        assert!(!needs("postgres", "connect"));
    }

    #[test]
    fn mariadb_is_needed_only_by_cases_that_reach_it() {
        let needs = |engine: &str, op: &str| {
            let mut case = case(engine, "expect: {}");
            case.action.op = op.to_owned();
            needs_mariadb(&case)
        };
        assert!(needs("mariadb", "create_table"));
        assert!(needs("none", "list_drivers"));
        assert!(!needs("mariadb", "dump"), "pending, so never run");
        assert!(!needs("mysql", "create_table"));
    }

    #[test]
    fn redis_is_needed_only_by_cases_that_reach_it() {
        let needs = |engine: &str, op: &str| {
            let mut case = case(engine, "expect: {}");
            case.action.op = op.to_owned();
            needs_redis(&case)
        };
        assert!(needs("redis", "key_edit"));
        assert!(needs("none", "list_drivers"));
        assert!(!needs("redis", "export"), "pending, so never run");
        assert!(!needs("mysql", "connect"));
    }

    #[test]
    fn mongodb_is_needed_only_by_cases_that_reach_it() {
        let needs = |engine: &str, op: &str| {
            let mut case = case(engine, "expect: {}");
            case.action.op = op.to_owned();
            needs_mongodb(&case)
        };
        assert!(needs("mongodb", "grid_edit"));
        assert!(needs("none", "list_drivers"));
        assert!(!needs("mongodb", "export"), "pending, so never run");
        assert!(!needs("mysql", "grid_edit"));
    }

    #[test]
    fn open_connections_needs_the_servers_it_lists() {
        let mut case = case("none", "expect: {}");
        case.action = serde_yaml::from_str(
            "{op: open_connections, params: {engines: [postgres, mysql, redis], idle_s: 1}}",
        )
        .expect("a well-formed action");
        assert!(needs_mysql(&case) && needs_redis(&case));
        assert!(!needs_mariadb(&case) && !needs_mssql(&case) && !needs_mongodb(&case));
    }

    #[test]
    fn mssql_is_needed_only_by_cases_that_reach_it() {
        let needs = |engine: &str, op: &str| {
            let mut case = case(engine, "expect: {}");
            case.action.op = op.to_owned();
            needs_mssql(&case)
        };
        assert!(needs("mssql", "run_script"));
        assert!(needs("none", "list_drivers"));
        assert!(!needs("mssql", "export"), "pending, so never run");
        assert!(!needs("mysql", "run_script"));
    }
}
