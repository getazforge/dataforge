//! Runs one case: setup, operation, checks, and teardown even when something failed.

use crate::case::Case;
use crate::check;
use crate::env::{Env, NO_ENGINE, SQLITE_ENGINE, SQLITE_OPS, SUPPORTED_ENGINES};
use crate::ops::{self, OpError};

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
    if case.engine == SQLITE_ENGINE && !SQLITE_OPS.contains(&case.action.op.as_str()) {
        return Verdict::Pending {
            reason: format!(
                "operation `{}` is not supported on SQLite yet",
                case.action.op
            ),
        };
    }
    // Before anything runs: setup, teardown and state queries would all reach the
    // default PostgreSQL source.
    if let Some(reason) = database_use_without_engine(case) {
        return Verdict::Fail {
            reasons: vec![reason],
        };
    }
    // Lives to the end of the case: dropping it removes the database file.
    let own_file;
    let env = if case.engine == SQLITE_ENGINE {
        own_file = match env.sqlite_case(&case.id) {
            Ok(own_file) => own_file,
            Err(err) => {
                return Verdict::Fail {
                    reasons: vec![format!("setup failed: {err:#}")],
                };
            }
        };
        &own_file.env
    } else {
        env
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
    use super::database_use_without_engine;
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
}
