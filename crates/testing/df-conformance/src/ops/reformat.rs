//! `reformat`: format a statement and check that only its layout changed.

use df_sql::Dialect;
use df_sql::format::{self, Style};
use df_sql::keywords::is_keyword;
use df_sql::lexer::{TokenKind, tokenize};

use super::{Check, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text"])?;
    let text = params.str("text")?;
    let reformat = |sql: &str| format::reformat(Dialect::Postgres, sql, &Style::default());
    let formatted = reformat(text);
    let original_rows = env.native.rows(text).await?;
    let formatted_rows = env.native.rows(&formatted).await;

    let report = report_checks(case, |line| match line {
        "format(format(text)) = format(text)" => {
            let twice = reformat(&formatted);
            Some(Check::new(
                twice == formatted,
                format!("formatted: {formatted:?}; twice: {twice:?}"),
            ))
        }
        "the token sequence, ignoring whitespace and keyword case, is unchanged" => {
            let (before, after) = (significant(text), significant(&formatted));
            Some(Check::new(
                before == after,
                format!(
                    "{} tokens before, {} after; formatted: {formatted:?}",
                    before.len(),
                    after.len()
                ),
            ))
        }
        "the formatted statement returns the same rows" => Some(match &formatted_rows {
            Ok(rows) => Check::new(
                *rows == original_rows,
                format!(
                    "{} rows before, {} after; formatted: {formatted:?}",
                    original_rows.len(),
                    rows.len()
                ),
            ),
            Err(err) => Check::new(false, format!("{err:#}; formatted: {formatted:?}")),
        }),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

/// The tokens that carry meaning, with keywords in one case.
fn significant(sql: &str) -> Vec<(TokenKind, String)> {
    tokenize(sql)
        .into_iter()
        .filter(|t| !t.kind.is_trivia())
        .map(|t| {
            let word = t.text(sql);
            if t.kind == TokenKind::Word && is_keyword(word) {
                (t.kind, word.to_ascii_lowercase())
            } else {
                (t.kind, word.to_owned())
            }
        })
        .collect()
}
