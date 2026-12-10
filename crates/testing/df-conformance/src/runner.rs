//! Runs one case: setup, operation, checks, and teardown even when something failed.

use crate::case::Case;
use crate::check;
use crate::env::{Env, SUPPORTED_ENGINES};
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
    if case.expect.golden.is_some() {
        return Verdict::Pending {
            reason: "golden-file comparison is not implemented yet".into(),
        };
    }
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
