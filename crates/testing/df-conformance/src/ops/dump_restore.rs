//! `dump_restore`: dump one schema with the vendor tool and restore it into a new,
//! empty database, which is dropped afterwards.

use anyhow::{Context, Result};
use df_core::dump::{self, DumpFormat, DumpOptions, RestoreOptions, ToolRun};
use df_core::{ConnectionProfile, CoreError};
use df_sql::quote;
use forge_secrets::SecretStore;

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::{Env, Native};

/// The tables the report lines name, with their seeded row counts.
const TABLES: [(&str, &str); 2] = [("catalog.categories", "25"), ("catalog.products", "2000")];

/// What one round trip showed.
struct RoundTrip {
    dump: ToolRun,
    restore: ToolRun,
    /// Rows of each of `TABLES` in the source and in the restored database.
    counts: Vec<(String, String)>,
    /// The restore of a file that does not exist, which the tool must fail.
    forced_failure: Result<ToolRun, CoreError>,
}

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&[
        "dump_tool",
        "restore_tool",
        "format",
        "source_schema",
        "target_database",
        "single_transaction",
    ])?;
    let format = match params.str("format")? {
        "plain" => DumpFormat::Plain,
        "custom" => DumpFormat::Custom,
        other => return Err(not_implemented("format", other)),
    };
    for (key, tool) in [
        ("dump_tool", "pg_dump"),
        ("restore_tool", format.restore_tool()),
    ] {
        let asked = params.str(key)?;
        if asked != tool {
            return Err(not_implemented(key, asked));
        }
    }
    let schema = params.str("source_schema")?;
    let database = params.str("target_database")?;
    let single_transaction = params.bool("single_transaction", false)?;

    let dir = env
        .work_dir
        .join(format!("dump_restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("schema.dump");
    let dump_options = DumpOptions::new(format, schema, &file);
    let mut restore_options = RestoreOptions::new(format, database, &file);
    restore_options.single_transaction = single_transaction;

    let drop_database = format!(
        "drop database if exists {} with (force)",
        quote::ident(database)
    );
    env.native.batch(&drop_database).await?;
    let result = round_trip(env, &dump_options, &restore_options).await;
    // Both run even when the round trip failed.
    let dropped = env.native.batch(&drop_database).await;
    let removed = std::fs::remove_dir_all(&dir).context("removing the dump");
    let trip = result?;
    dropped?;
    removed?;

    let password = match &env.default_profile().password {
        Some(reference) => env.secrets.get(reference)?,
        None => None,
    }
    .context("the data source has no password to look for")?;

    Ok(OpOutcome {
        report: report_checks(case, |line| {
            check(line, &trip, password.as_str(), single_transaction)
        }),
        ..Default::default()
    })
}

async fn round_trip(
    env: &Env,
    dump_options: &DumpOptions,
    restore_options: &RestoreOptions,
) -> Result<RoundTrip> {
    let source = env.default_profile();
    let secrets: &dyn SecretStore = env.secrets.as_ref();
    env.native
        .batch(&format!(
            "create database {}",
            quote::ident(&restore_options.database)
        ))
        .await?;
    let dump = dump::dump(&source, secrets, dump_options).await?;
    let restore = dump::restore(&source, secrets, restore_options).await?;
    let counts = counts(env, &source, &restore_options.database).await?;

    let mut missing = restore_options.clone();
    missing.file = restore_options.file.with_extension("missing");
    let forced_failure = dump::restore(&source, secrets, &missing).await;

    Ok(RoundTrip {
        dump,
        restore,
        counts,
        forced_failure,
    })
}

async fn counts(
    env: &Env,
    source: &ConnectionProfile,
    database: &str,
) -> Result<Vec<(String, String)>> {
    let mut profile = source.clone();
    profile.config.database = database.to_owned();
    let target = Native::connect(&profile, env.secrets.as_ref()).await?;
    let mut counts = Vec::new();
    for (table, _) in TABLES {
        let sql = format!("select count(*) from {table}");
        counts.push((env.native.value(&sql).await?, target.value(&sql).await?));
    }
    Ok(counts)
}

fn check(line: &str, trip: &RoundTrip, password: &str, single_transaction: bool) -> Option<Check> {
    let commands = [&trip.dump.command_line, &trip.restore.command_line];
    match line {
        "the command line of each tool is shown without the password" => Some(Check::new(
            commands.iter().all(|c| !c.contains(password)),
            format!("shown: {commands:?}"),
        )),
        "target catalog.categories has 25 rows and catalog.products has 2000 rows, equal to the source"
        | "target row counts equal the source (25 and 2000)" => {
            let equal = TABLES
                .iter()
                .zip(&trip.counts)
                .all(|((_, rows), (source, target))| source == rows && target == rows);
            Some(Check::new(
                equal,
                format!("(source, target) rows: {:?}", trip.counts),
            ))
        }
        "the tool's exit code and output are shown; a non-zero exit code is reported as failure" => {
            let succeeded = [&trip.dump, &trip.restore]
                .iter()
                .all(|run| run.exit_code == Some(0));
            let failed = matches!(
                &trip.forced_failure,
                Err(CoreError::ToolFailed(run))
                    if run.exit_code.is_some_and(|code| code != 0) && !run.stderr.is_empty()
            );
            Some(Check::new(
                succeeded && failed,
                format!(
                    "dump: {}; restore: {}; restore of a missing file: {:?}",
                    trip.dump, trip.restore, trip.forced_failure
                ),
            ))
        }
        "the command line contains --single-transaction whenever the option is on" => {
            let shown = trip
                .restore
                .command_line
                .split(' ')
                .any(|word| word == "--single-transaction");
            Some(Check::new(
                shown == single_transaction,
                format!("shown: {}", trip.restore.command_line),
            ))
        }
        _ => None,
    }
}

fn not_implemented(key: &str, value: &str) -> OpError {
    OpError::Pending(format!("{key} `{value}` is not implemented yet"))
}
