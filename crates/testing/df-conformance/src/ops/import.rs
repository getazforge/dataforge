//! `import` and `import_preview`: import a file into a table, as the Import action does,
//! and the column types it proposes for a new table.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use df_core::Format;
use df_core::import::{self, ImportOptions, NewTable, OnError};
use df_core::transfer::TableId;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, open_session, report_checks, split_table,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["file", "target", "create_table", "header", "on_error"])?;
    let (path, format) = file(env, params)?;
    let (schema, table) = split_table(params.str("target")?)?;
    let options = ImportOptions {
        format,
        header: params.bool("header", true)?,
        create: params
            .bool("create_table", false)?
            .then_some(NewTable::Proposed),
        columns: Vec::new(),
        on_error: on_error(params)?,
    };

    let engine = env.default_profile().config.engine;
    let mut session = open_session(env, None).await?;
    let result = import::to_table(
        session.as_mut(),
        engine,
        &path,
        &TableId {
            schema: schema.to_owned(),
            table: table.to_owned(),
        },
        options,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .await;
    let mut outcome = OpOutcome {
        sent: session.take_sent(),
        ..Default::default()
    };
    let report = match result {
        Ok(report) => report,
        Err(err) => {
            outcome.error = Some(err.to_string());
            outcome.report = report_checks(case, |_| None);
            return Ok(outcome);
        }
    };
    outcome.error = report.rejected.first().map(|r| r.error.to_string());

    let rejected: Vec<String> = report.rejected.iter().map(ToString::to_string).collect();
    let mut summary = format!(
        "{} rows imported, {} rejected",
        report.imported,
        rejected.len()
    );
    if !rejected.is_empty() {
        summary = format!("{summary}: {}", rejected.join("; "));
    }
    let target = format!("{schema}.{table}");
    let comma_values = env
        .native
        .value(&format!(
            "select count(*) from {target} where name like '%,%'"
        ))
        .await
        .ok();
    let null_dates = env
        .native
        .value(&format!(
            "select count(*) from {target} where joined is null"
        ))
        .await
        .ok();
    outcome.report = report_checks(case, |line| {
        if !line.contains(" rows imported, ") {
            return None;
        }
        if line == summary {
            return Some(Check::new(true, summary.clone()));
        }
        if let Some(rest) = line.strip_prefix(&format!("{summary}; ")) {
            let actual = new_table_facts(comma_values.as_deref(), null_dates.as_deref());
            return Some(Check::new(rest == actual, format!("{summary}; {actual}")));
        }
        Some(Check::new(false, summary.clone()))
    });
    Ok(outcome)
}

pub async fn preview(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["file", "header"])?;
    let (path, format) = file(env, params)?;
    let engine = env.default_profile().config.engine;
    let columns = import::sample(engine, &path, &format, params.bool("header", true)?, 0)
        .await?
        .columns;
    let proposed: Vec<String> = columns
        .iter()
        .map(|c| format!("{} {}", c.name, c.sql_type.name(engine)))
        .collect();
    let actual = format!("proposed types: {}", proposed.join(", "));
    Ok(OpOutcome {
        report: report_checks(case, |line| Some(Check::equals(line, &actual))),
        ..Default::default()
    })
}

/// The file a case names, relative to `tests/conformance`, and its format.
fn file(env: &Env, params: &Params<'_>) -> Result<(PathBuf, Format), OpError> {
    let name = params.str("file")?;
    let conformance_dir = env.golden_dir.parent().unwrap_or(Path::new("."));
    let path = conformance_dir.join(name);
    let format = Format::of_path(&path)
        .ok_or_else(|| OpError::Pending(format!("importing `{name}` is not implemented yet")))?;
    Ok((path, format))
}

fn on_error(params: &Params<'_>) -> Result<OnError, OpError> {
    match params.opt_str("on_error")? {
        None | Some("abort") => Ok(OnError::Abort),
        Some("skip_and_report") => Ok(OnError::SkipAndReport),
        Some(other) => Err(OpError::Pending(format!(
            "on_error `{other}` is not implemented yet"
        ))),
    }
}

/// What the people.csv case says about the new table, from what the server holds.
fn new_table_facts(comma_values: Option<&str>, null_dates: Option<&str>) -> String {
    let comma = match comma_values {
        Some("1") => "the quoted comma stays inside one value",
        _ => "the quoted comma was not kept in one value",
    };
    let null = match null_dates {
        Some("1") => "the empty last field becomes NULL",
        _ => "the empty last field did not become NULL",
    };
    format!("{comma}; {null}")
}
