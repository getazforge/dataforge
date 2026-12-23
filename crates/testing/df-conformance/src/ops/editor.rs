//! `editor_*`: the SQL editor's text operations (EDT-015), on the buffer a case gives.

use anyhow::anyhow;
use df_core::editor::{Buffer, Matches};
use df_sql::Dialect;

use super::{Check, OpError, OpOutcome, OpResult, Params, count_of, report_checks};
use crate::case::Case;

pub fn run(case: &Case, params: &Params<'_>) -> OpResult {
    match case.action.op.as_str() {
        "editor_find" => find(case, params),
        "editor_replace_all" => replace_all(case, params),
        "editor_toggle_line_comment" => toggle_line_comment(case, params),
        "editor_duplicate_line" => duplicate_line(case, params),
        "editor_toggle_case" => toggle_case(case, params),
        "editor_select_all_occurrences" => select_all_occurrences(case, params),
        "editor_join_lines" => join_lines(case, params),
        other => Err(OpError::Pending(format!(
            "operation `{other}` is not implemented yet"
        ))),
    }
}

fn find(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "query"])?;
    let query = params.str("query")?;
    let buffer = Buffer::new(params.str("text")?);
    let Matches { ranges, current } = buffer.find(query);
    let count = ranges.len();
    let current = current.map_or(0, |index| index + 1);
    // Every highlighted range has to spell the query.
    let all_spell_it = ranges
        .iter()
        .all(|range| buffer.text()[range.clone()].eq_ignore_ascii_case(query));
    let summary = format!(
        "{count} matches, current = {current} (shown as {current}/{count}); all {} are highlighted",
        spelled(count)
    );
    Ok(outcome(case, |line| {
        line.contains(" matches, current = ").then(|| {
            Check::new(
                all_spell_it && summary == line,
                format!("app reports: {summary}; highlighted: {ranges:?}"),
            )
        })
    }))
}

fn replace_all(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "query", "replacement"])?;
    let mut buffer = Buffer::new(params.str("text")?);
    buffer.replace_all(params.str("query")?, params.str("replacement")?);
    Ok(outcome(case, |line| buffer_check(line, &buffer)))
}

fn toggle_line_comment(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "caret_line", "dialect"])?;
    let dialect = match params.str("dialect")? {
        "postgres" => Dialect::Postgres,
        other => {
            return Err(OpError::Pending(format!(
                "`dialect: {other}` is not implemented yet"
            )));
        }
    };
    let mut buffer = buffer_at_line(params)?;
    buffer.toggle_line_comment(dialect);
    Ok(outcome(case, |line| {
        buffer_check(line, &buffer).or_else(|| caret_check(line, &buffer))
    }))
}

fn duplicate_line(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "caret_line"])?;
    let mut buffer = buffer_at_line(params)?;
    buffer.duplicate();
    Ok(outcome(case, |line| {
        buffer_check(line, &buffer).or_else(|| caret_check(line, &buffer))
    }))
}

fn toggle_case(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "selection"])?;
    let mut buffer = Buffer::new(params.str("text")?);
    // Byte offsets.
    let selected = match params.indexes("selection")?[..] {
        [start, end] => buffer.select(start..end),
        _ => false,
    };
    if !selected {
        return Err(OpError::Failed(anyhow!(
            "parameter `selection` should be a `[start, end]` range of the text"
        )));
    }
    buffer.toggle_case();
    Ok(outcome(case, |line| buffer_check(line, &buffer)))
}

fn select_all_occurrences(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "word", "type"])?;
    let mut buffer = Buffer::new(params.str("text")?);
    let found = buffer.select_all_occurrences(params.str("word")?);
    let carets = if found == 0 {
        0
    } else {
        buffer.selections().len()
    };
    buffer.type_text(params.str("type")?);
    let carets = count_of(carets, "caret");
    Ok(outcome(case, |line| {
        if line.ends_with(" carets") {
            Some(Check::equals(line, &carets))
        } else {
            buffer_check(line, &buffer)
        }
    }))
}

fn join_lines(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["text", "caret_line"])?;
    let mut buffer = buffer_at_line(params)?;
    buffer.join_lines();
    Ok(outcome(case, |line| buffer_check(line, &buffer)))
}

/// The case's text with the caret at the start of `caret_line`.
fn buffer_at_line(params: &Params<'_>) -> Result<Buffer, OpError> {
    let mut buffer = Buffer::new(params.str("text")?);
    let line = params.u64("caret_line")?;
    if !usize::try_from(line).is_ok_and(|line| buffer.move_to_line(line)) {
        return Err(OpError::Failed(anyhow!("the text has no line {line}")));
    }
    Ok(buffer)
}

fn buffer_check(line: &str, buffer: &Buffer) -> Option<Check> {
    line.starts_with("buffer = ")
        .then(|| Check::equals(line, &format!("buffer = {:?}", buffer.text())))
}

fn caret_check(line: &str, buffer: &Buffer) -> Option<Check> {
    line.starts_with("caret is on line ")
        .then(|| Check::equals(line, &format!("caret is on line {}", buffer.caret_line())))
}

/// A count as the find report writes it.
fn spelled(count: usize) -> String {
    const WORDS: [&str; 10] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    WORDS
        .get(count)
        .map_or_else(|| count.to_string(), |word| (*word).to_owned())
}

fn outcome(case: &Case, check: impl FnMut(&str) -> Option<Check>) -> OpOutcome {
    OpOutcome {
        report: report_checks(case, check),
        ..OpOutcome::default()
    }
}
