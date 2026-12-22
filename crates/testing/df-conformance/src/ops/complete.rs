//! `complete`: what the editor offers with the caret at a place in a text.

use df_core::Explorer;
use df_core::completion::{Suggestion, complete};

use super::{Check, OpError, OpOutcome, OpResult, Params, open_session, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "caret"])?;
    // No limit of the popup is measured yet, and an unmeasured limit would fail the case.
    if let Some(limit) = case.expect.limits.keys().next() {
        return Err(OpError::Pending(format!(
            "limit `{limit}` is not measured yet"
        )));
    }
    let text = params.str("text")?;
    // A byte offset, or `end`.
    let caret = if matches!(params.opt_str("caret"), Ok(Some("end"))) {
        text.len()
    } else {
        usize::try_from(params.u64("caret")?)?
    };

    let mut explorer = Explorer::new(open_session(env, None).await?);
    let suggestions = complete(text, caret, &mut explorer).await?;
    Ok(OpOutcome {
        sent: explorer.take_sent(),
        report: report_checks(case, |line| check(line, &suggestions)),
        ..OpOutcome::default()
    })
}

fn check(line: &str, suggestions: &[Suggestion]) -> Option<Check> {
    let expected: Vec<&str> = line
        .strip_prefix("suggestions are ")?
        .strip_suffix(" (table order), each with its type")?
        .split(", ")
        .collect();
    let names: Vec<&str> = suggestions.iter().map(|s| s.name.as_str()).collect();
    let typed = suggestions.iter().all(|s| !s.type_name.is_empty());
    let offered: Vec<String> = suggestions
        .iter()
        .map(|s| format!("{} {}", s.name, s.type_name))
        .collect();
    Some(Check::new(
        names == expected && typed,
        format!("app suggests: {}", offered.join(", ")),
    ))
}
