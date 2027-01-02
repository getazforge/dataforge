//! `export`: writes the rows of a table or of a query to a file. It never writes to the
//! data source, and Ctrl-C leaves the file as it was.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use anyhow::{Context, bail, ensure};
use df_core::connection::{ProfileStore, SavedProfile};
use df_core::export::{ExportOptions, NewFile, to_writer};
use df_core::query::{HELD_ROWS, Streamed, check_read, split};
use df_core::{Format, QueryTab, TableGrid};
use df_driver_api::{Canceller, Engine, RowStream};
use df_sql::Statement;
use serde_json::json;
use tokio::signal::ctrl_c;

use crate::arguments::{Export, Rows, Script};
use crate::console::Password;
use crate::failure::Failure;
use crate::query::{connect, open, read};
use crate::sources::saved;

/// How long the server has to take the cancel of an interrupted export.
const CANCEL_GRACE: Duration = Duration::from_secs(5);

/// Everything is checked before the data source is connected to.
pub async fn run(
    store: &ProfileStore,
    export: Export,
    json: bool,
    password: Password<'_>,
    remarks: &mut dyn Write,
) -> Result<String, Failure> {
    let to = export.to.as_path();
    let saved = saved(store, &export.source).map_err(anyhow::Error::from)?;
    let options = ExportOptions {
        format: format(export.format.as_deref(), to, saved.profile.config.engine)?,
        header: true,
    };
    check_target(to, export.overwrite)?;
    let rows = match export.rows {
        Rows::Table { schema, name } => {
            table(store, saved, (&schema, &name), to, options, password).await?
        }
        Rows::Query(script) => query(store, saved, script, to, options, password, remarks).await?,
    };
    let path = to.display().to_string();
    Ok(if json {
        json!({ "rows": rows, "path": path }).to_string()
    } else {
        let count = if rows == 1 { "row" } else { "rows" };
        format!("Exported {rows} {count} to {path}")
    })
}

/// The format called `name`, or without one that of the file's extension.
fn format(name: Option<&str>, to: &Path, engine: Engine) -> anyhow::Result<Format> {
    let mut formats = [
        ("csv", Format::Csv),
        ("json", Format::Json),
        ("xlsx", Format::Xlsx(engine)),
        ("sql-insert", Format::Insert(engine)),
        ("markdown", Format::Markdown),
    ]
    .into_iter();
    let found = if let Some(name) = name {
        let found = formats.find(|(known, _)| *known == name);
        found.context("unknown format: --format takes csv, json, xlsx, sql-insert or markdown")?
    } else {
        let extension = to.extension().unwrap_or_default();
        let found = formats.find(|(_, format)| extension.eq_ignore_ascii_case(format.extension()));
        found.context("the extension of the file is not one of a format: give --format")?
    };
    let format = found.1;
    let has_it = engine != Engine::MongoDb || !matches!(format, Format::Insert(_));
    ensure!(has_it, "{engine} has no SQL inserts");
    Ok(format)
}

fn check_target(to: &Path, overwrite: bool) -> anyhow::Result<()> {
    let path = to.display();
    match fs::metadata(to) {
        Ok(found) if !found.is_file() => bail!("{path} is not a file"),
        Ok(_) if !overwrite => bail!("{path} already exists (--overwrite replaces it)"),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("cannot write {path}")),
    }
}

/// As the app's Export window does it.
async fn table(
    store: &ProfileStore,
    mut saved: SavedProfile,
    (schema, name): (&str, &str),
    to: &Path,
    options: ExportOptions,
    password: Password<'_>,
) -> Result<u64, Failure> {
    let session = connect(store, &mut saved, true, password).await?;
    let engine = saved.profile.config.engine;
    let opened = TableGrid::open(session, engine, schema, name, 1).await;
    let mut grid = opened.map_err(anyhow::Error::from)?;
    let canceller = grid.canceller();
    let cancel = AtomicBool::new(false);
    let mut progress = |_| {};
    let export = async {
        let rows = grid.export(to, options, &cancel, &mut progress).await;
        Ok(rows.map_err(anyhow::Error::from)?)
    };
    stoppable(export, ctrl_c(), canceller).await
}

async fn query(
    store: &ProfileStore,
    saved: SavedProfile,
    script: Script,
    to: &Path,
    options: ExportOptions,
    password: Password<'_>,
    remarks: &mut dyn Write,
) -> Result<u64, Failure> {
    let script = read(script, &mut io::empty())?;
    let engine = saved.profile.config.engine;
    let statements = split(engine, &script);
    let [statement] = statements.as_slice() else {
        return Err(anyhow::anyhow!("an export takes exactly one statement").into());
    };
    check_read(engine, statement.text).map_err(|error| {
        Failure::of_statement(&script, statement, &error).because("an export never writes")
    })?;

    let mut tab = open(store, saved, true, password).await?;
    let canceller = tab.canceller();
    let export = write_query(&mut tab, &script, statement, to, options, remarks);
    stoppable(export, ctrl_c(), canceller).await
}

async fn write_query(
    tab: &mut QueryTab,
    script: &str,
    statement: &Statement<'_>,
    to: &Path,
    options: ExportOptions,
    remarks: &mut dyn Write,
) -> Result<u64, Failure> {
    let file = NewFile::create(to).map_err(anyhow::Error::from)?;
    let write = async |rows: &mut dyn RowStream| {
        // Without `create`: an open still under way when the export is dropped must not
        // bring the file back.
        let mut out = tokio::fs::File::options()
            .write(true)
            .open(file.path())
            .await?;
        to_writer(rows, &mut out, options).await
    };
    let ran = tab.stream_read(statement.text, write).await;
    for notice in tab.take_notices() {
        writeln!(remarks, "notice: {notice}").map_err(anyhow::Error::from)?;
    }
    let ran = ran.map_err(|error| Failure::of_statement(script, statement, &error))?;
    let rows = match ran {
        Streamed::Rows { read, cut: false } => read,
        Streamed::Rows { cut: true, .. } => {
            let cut = anyhow::anyhow!(
                "the result has more than {HELD_ROWS} rows, and this statement cannot be read \
                 by pages: nothing was exported"
            );
            return Err(cut.into());
        }
        Streamed::Changed(_) => {
            return Err(anyhow::anyhow!("the statement returns no rows to export").into());
        }
    };
    file.keep().await.map_err(anyhow::Error::from)?;
    Ok(rows)
}

/// What `export` ends with, unless `stop` comes first: then the running statement is
/// cancelled and `export` is dropped, and with it the file it was writing.
async fn stoppable<T>(
    export: impl Future<Output = Result<T, Failure>>,
    stop: impl Future<Output = io::Result<()>>,
    canceller: Arc<dyn Canceller>,
) -> Result<T, Failure> {
    let mut export = Box::pin(export);
    tokio::select! {
        // `stop` first: Ctrl-C is watched for before the export makes its file.
        biased;
        signal = stop => signal.context("cannot watch for Ctrl-C").map_err(Failure::from)?,
        done = &mut export => return done,
    }
    // The cancel starts while the statement is still the session's running one. The export
    // is not polled again, so it cannot replace the target; dropping it also lets a
    // cancel that waits for the statement to end do so.
    let cancel = async { tokio::join!(biased; canceller.cancel(), async { drop(export) }) };
    // The process ends either way, and its connections with it.
    let _ = tokio::time::timeout(CANCEL_GRACE, cancel).await;
    Err(anyhow::anyhow!("interrupted: nothing was exported").into())
}

#[cfg(test)]
mod tests;
