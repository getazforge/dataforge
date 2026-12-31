//! The MySQL round trip, `mysqldump` then `mysql`, and the scope of a dump.

use anyhow::{Context, Result};
use df_core::CoreError;
use df_core::dump::{self, DumpOptions, RestoreOptions, ToolRun};
use df_sql::quote;
use forge_secrets::SecretStore;

use super::{dump_dir, not_implemented, password};
use crate::case::Case;
use crate::env::Env;
use crate::ops::{Check, OpOutcome, OpResult, Params, report_checks};

/// The rows the case names, as seeded.
const SEEDED: [(&str, &str); 2] = [("orders", "10000"), ("order_items", "20000")];

/// A table or view and its row count.
type Counts = Vec<(String, String)>;

/// What one round trip showed.
struct RoundTrip {
    dump: ToolRun,
    restore: ToolRun,
    source: Counts,
    target: Counts,
}

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&[
        "dump_tool",
        "restore_tool",
        "source_schema",
        "target_schema",
    ])?;
    for (key, tool) in [("dump_tool", "mysqldump"), ("restore_tool", "mysql")] {
        let asked = params.str(key)?;
        if asked != tool {
            return Err(not_implemented(key, asked));
        }
    }
    let source = params.str("source_schema")?;
    let target = params.str("target_schema")?;

    let dir = dump_dir(env)?;
    let file = dir.join("schema.sql");
    let dump_options = DumpOptions::mysql(&[source], &file)?;
    let restore_options = RestoreOptions::mysql(target, &file);

    let drop_target = format!("drop database if exists {}", quote::mysql_ident(target));
    env.native.batch(&drop_target).await?;
    let result = round_trip(env, &dump_options, &restore_options).await;
    // Both run even when the round trip failed.
    let dropped = env.native.batch(&drop_target).await;
    let removed = std::fs::remove_dir_all(&dir).context("removing the dump");
    let trip = result?;
    dropped?;
    removed?;

    let password = password(env)?;
    Ok(OpOutcome {
        report: report_checks(case, |line| check(line, &trip, password.as_str())),
        ..Default::default()
    })
}

async fn round_trip(
    env: &Env,
    dump_options: &DumpOptions,
    restore_options: &RestoreOptions,
) -> Result<RoundTrip> {
    let profile = env.default_profile();
    let secrets: &dyn SecretStore = env.secrets.as_ref();
    let target = &restore_options.database;
    env.native
        .batch(&format!("create database {}", quote::mysql_ident(target)))
        .await?;
    let dump = dump::dump(&profile, secrets, dump_options, &mut |_| {}).await?;
    let restore = dump::restore(&profile, secrets, restore_options, &mut |_| {}).await?;
    Ok(RoundTrip {
        dump,
        restore,
        source: counts(env, &dump_options.schemas[0]).await?,
        target: counts(env, target).await?,
    })
}

/// The row count of every table and view of `database`, by name.
async fn counts(env: &Env, database: &str) -> Result<Counts> {
    let tables = format!(
        "select table_name from information_schema.tables \
         where table_schema = '{}' order by table_name",
        database.replace('\\', r"\\").replace('\'', "''")
    );
    let mut counts = Vec::new();
    for row in env.native.rows(&tables).await? {
        let table = row
            .into_iter()
            .next()
            .flatten()
            .context("a table has no name")?;
        let sql = format!(
            "select count(*) from {}.{}",
            quote::mysql_ident(database),
            quote::mysql_ident(&table)
        );
        let rows = env.native.value(&sql).await?;
        counts.push((table, rows));
    }
    Ok(counts)
}

fn check(line: &str, trip: &RoundTrip, password: &str) -> Option<Check> {
    match line {
        "target has the 8 tables and views of the source with equal row counts (orders 10000, order_items 20000)" =>
        {
            let seeded = SEEDED.iter().all(|(table, rows)| {
                trip.target
                    .iter()
                    .any(|(name, count)| name == table && count == rows)
            });
            Some(Check::new(
                trip.source.len() == 8 && trip.source == trip.target && seeded,
                format!("source: {:?}; target: {:?}", trip.source, trip.target),
            ))
        }
        "the command line of each tool is shown without the password" => {
            let commands = [&trip.dump.command_line, &trip.restore.command_line];
            Some(Check::new(
                commands.iter().all(|c| !c.contains(password)),
                format!("shown: {commands:?}"),
            ))
        }
        _ => None,
    }
}

/// `dump`: what the app does with the databases chosen for a dump.
pub fn dump_scope(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["dump_tool", "databases"])?;
    let tool = params.str("dump_tool")?;
    if tool != "mysqldump" {
        return Err(not_implemented("dump_tool", tool));
    }
    if !params.has("databases") || !params.strings("databases")?.is_empty() {
        return Err(not_implemented("databases", "a named database"));
    }
    // Refused while the options are built, so there is nothing to run a tool with.
    let refused = DumpOptions::mysql(&[], "unused.sql").err();
    let error = refused.as_ref().map(ToString::to_string);
    Ok(OpOutcome {
        report: report_checks(case, |line| match line {
            "the dialog requires a database selection, or states 'all databases' explicitly before the run" => {
                Some(Check::new(
                    matches!(refused, Some(CoreError::NoDatabaseChosen)),
                    format!("app reports: {error:?}"),
                ))
            }
            _ => None,
        }),
        ..Default::default()
    })
}
