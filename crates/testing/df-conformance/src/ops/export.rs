//! `export`: export a table tab to a file, as the tab's Export action does.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use df_core::export::ExportOptions;
use df_core::import::{ImportOptions, OnError};
use df_core::transfer::TableId;
use df_core::{CoreError, Format, TableGrid};

use super::{
    Check, DEFAULT_PAGE_SIZE, OpError, OpOutcome, OpResult, Params, open_grid, open_session,
    report_checks, rss_mb, split_table,
};
use crate::case::Case;
use crate::env::Env;

const CANCEL_LINE: &str = "a cancelled export removes its partial file";
/// Where the extra export that checks cancellation is stopped.
const CANCEL_AT_FRACTION: f64 = 0.1;
/// Exports up to this size are kept for the golden-file comparison.
const KEEP_OUTPUT_BYTES: u64 = 1 << 20;
/// Batches between memory samples.
const RSS_SAMPLE_EVERY: usize = 100;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&[
        "table",
        "format",
        "formats",
        "header",
        "target",
        "cancel_at_fraction",
        "order_by",
    ])?;
    let formats = formats(params)?;
    check_supported(params)?;
    let table = params.str("table")?;
    let header = params.bool("header", true)?;
    let options = ExportOptions {
        format: formats[0].clone(),
        header,
    };

    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        table,
        DEFAULT_PAGE_SIZE,
    )
    .await?;
    if let Some(order) = params.opt_str("order_by")? {
        grid.apply("", order).await?;
    }
    let loaded = grid.window().rows.len();
    let columns: Vec<String> = grid
        .window()
        .columns
        .iter()
        .map(|c| c.name.clone())
        .collect();

    let path = env
        .work_dir
        .join(format!("{}.{}", case.id, options.format.extension()));
    let rss_before = rss_mb().unwrap_or_default();
    let mut rss_peak = rss_before;
    let mut batches = 0usize;
    let mut last_progress = 0u64;
    let never = AtomicBool::new(false);
    let rows = grid
        .export(&path, options.clone(), &never, &mut |total| {
            batches += 1;
            last_progress = total;
            if batches.is_multiple_of(RSS_SAMPLE_EVERY) {
                rss_peak = rss_peak.max(rss_mb().unwrap_or_default());
            }
        })
        .await?;
    rss_peak = rss_peak.max(rss_mb().unwrap_or_default());

    let lines = count_lines(&path)?;
    let first_line = first_line(&path)?;
    let output = keep_small(&path)?;
    let mut files = vec![(options.format.clone(), path)];

    let mut extras = Vec::new();
    for format in &formats[1..] {
        let options = ExportOptions {
            format: format.clone(),
            header,
        };
        extras.push(compare_extra(&mut grid, env, case, options, &mut files).await?);
    }
    let extras_ok = extras.iter().all(|(_, ok)| *ok);
    let extras_detail: Vec<&str> = extras.iter().map(|(detail, _)| detail.as_str()).collect();

    let round_trip_line = format!(
        "importing each file back gives the same {} rows",
        number_word(usize::try_from(rows).unwrap_or(usize::MAX))
    );
    let mut round_trip_check = match case.expect.report.contains(&round_trip_line) {
        true => Some(round_trip(env, table, &files, header).await?),
        false => None,
    };
    for (_, file) in &files {
        std::fs::remove_file(file)?;
    }

    let mut cancel_check = if case.expect.report.iter().any(|l| l == CANCEL_LINE) {
        Some(cancelled_export(&mut grid, env, case, options, rows).await?)
    } else {
        None
    };

    let mut outcome = OpOutcome {
        sent: grid.take_sent(),
        output,
        ..Default::default()
    };
    outcome
        .measured
        .insert("rss_growth_mb_max".into(), rss_peak - rss_before);
    let progress_shown = batches > 1 && last_progress == rows;
    outcome.report = report_checks(case, |line| {
        if line.starts_with("the file has ") {
            let actual = format!(
                "the file has {lines} lines (header + {rows} rows) although the grid had loaded {loaded}"
            );
            return Some(Check::equals(line, &actual));
        }
        if line.starts_with("the first line is the ") {
            let actual = format!(
                "the first line is the {} column names in table order",
                number_word(columns.len())
            );
            let header_ok = first_line == columns.join(",");
            return Some(Check::new(
                line == actual && header_ok,
                format!("first line: {first_line:?}; table columns: {columns:?}"),
            ));
        }
        if line.ends_with(" lines written; progress shows rows written and can be cancelled") {
            let actual =
                format!("{lines} lines written; progress shows rows written and can be cancelled");
            return Some(Check::new(
                line == actual && progress_shown,
                format!(
                    "{actual}; progress reported {batches} times, last at {last_progress} rows"
                ),
            ));
        }
        if line == CANCEL_LINE {
            return cancel_check.take();
        }
        if line.starts_with("importing each file back gives the same ") {
            return Some(match round_trip_check.take() {
                Some(check) if line == round_trip_line => check,
                _ => Check::new(false, format!("the export wrote {rows} rows")),
            });
        }
        if line.starts_with("TSV equals golden/") {
            return Some(Check::new(extras_ok, extras_detail.join("; ")));
        }
        if line.starts_with("CSV equals golden/") {
            return Some(Check::new(
                true,
                "compared byte for byte with expect.golden",
            ));
        }
        None
    });
    Ok(outcome)
}

/// `format`, or the list in `formats`; the first one is the export checked in full.
fn formats(params: &Params<'_>) -> Result<Vec<Format>, OpError> {
    let names = match params.opt_str("format")? {
        Some(format) => vec![format],
        None => params.strings("formats")?,
    };
    let formats: Vec<Format> = names
        .iter()
        .map(|name| match *name {
            "csv" => Ok(Format::Csv),
            "tsv" => Ok(Format::Tsv),
            "json" => Ok(Format::Json),
            other => Err(OpError::Pending(format!(
                "export format `{other}` is not implemented yet"
            ))),
        })
        .collect::<Result<_, _>>()?;
    if formats.is_empty() {
        return Err(OpError::Failed(anyhow::anyhow!("no export format given")));
    }
    Ok(formats)
}

/// Exports in another format and compares the file with the golden file of the same
/// name as `expect.golden`, with that format's extension. The file is added to `files`.
async fn compare_extra(
    grid: &mut TableGrid,
    env: &Env,
    case: &Case,
    options: ExportOptions,
    files: &mut Vec<(Format, PathBuf)>,
) -> Result<(String, bool), OpError> {
    let ext = options.format.extension();
    let Some(golden) = case.expect.golden.as_deref() else {
        return Ok((format!("{ext}: no golden file to compare with"), false));
    };
    let golden = Path::new(golden).with_extension(ext);
    let path = env.work_dir.join(format!("{}.{ext}", case.id));
    grid.export(&path, options.clone(), &AtomicBool::new(false), &mut |_| {})
        .await?;
    let actual = std::fs::read(&path)?;
    files.push((options.format, path));
    let expected = std::fs::read(env.golden_dir.join(&golden))?;
    let ok = actual == expected;
    Ok((
        format!(
            "{} equals golden/{}: {ok}",
            ext.to_uppercase(),
            golden.display()
        ),
        ok,
    ))
}

fn check_supported(params: &Params<'_>) -> Result<(), OpError> {
    if params
        .opt_str("target")?
        .is_some_and(|target| target != "file")
    {
        return Err(OpError::Pending(
            "export targets other than a file are not implemented yet".into(),
        ));
    }
    if !params.is_unset("cancel_at_fraction") {
        return Err(OpError::Pending(
            "cancelling at a given fraction is not implemented yet".into(),
        ));
    }
    Ok(())
}

/// Exports again and cancels part-way: the export must stop and leave no file.
async fn cancelled_export(
    grid: &mut TableGrid,
    env: &Env,
    case: &Case,
    options: ExportOptions,
    rows: u64,
) -> Result<Check, OpError> {
    let path = env.work_dir.join(format!(
        "{}-cancelled.{}",
        case.id,
        options.format.extension()
    ));
    let cancel = AtomicBool::new(false);
    let stop_at = (rows as f64 * CANCEL_AT_FRACTION) as u64;
    let mut stopped_at = 0;
    let result = grid
        .export(&path, options, &cancel, &mut |total| {
            if total >= stop_at && !cancel.load(Ordering::Relaxed) {
                stopped_at = total;
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .await;
    let removed = !path.exists();
    let cancelled = matches!(result, Err(CoreError::ExportCancelled));
    let usable = grid.count().await.is_ok();
    Ok(Check::new(
        cancelled && removed && usable,
        format!(
            "cancelled at {stopped_at} rows: {cancelled}; file removed: {removed}; tab usable afterwards: {usable}"
        ),
    ))
}

/// Imports each exported file into an empty copy of `table` and compares the rows
/// with the original's, through the native client.
async fn round_trip(
    env: &Env,
    table: &str,
    files: &[(Format, PathBuf)],
    header: bool,
) -> Result<Check, OpError> {
    let (schema, name) = split_table(table)?;
    let copy_name = format!("{name}_back");
    let copy = format!("{schema}.{copy_name}");
    env.native
        .batch(&format!("create table {copy} (like {table})"))
        .await?;
    let expected = env
        .native
        .rows(&format!("select * from {table} order by 1"))
        .await?;
    let mut all_ok = true;
    let mut details = Vec::new();
    for (format, file) in files {
        let mut session = open_session(env, None).await?;
        let options = ImportOptions {
            format: format.clone(),
            header,
            create_table: false,
            columns: Vec::new(),
            on_error: OnError::Abort,
        };
        let imported = df_core::import::to_table(
            session.as_mut(),
            env.default_profile().config.engine,
            file,
            &TableId {
                schema: schema.to_owned(),
                table: copy_name.clone(),
            },
            options,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .await;
        let actual = env
            .native
            .rows(&format!("select * from {copy} order by 1"))
            .await?;
        env.native.batch(&format!("truncate {copy}")).await?;
        let ok = imported.is_ok() && actual == expected;
        all_ok &= ok;
        details.push(match imported {
            Ok(report) => format!(
                "{}: {} rows back, same: {ok}",
                format.extension(),
                report.imported
            ),
            Err(err) => format!("{}: import failed: {err}", format.extension()),
        });
    }
    env.native.batch(&format!("drop table {copy}")).await?;
    Ok(Check::new(all_ok, details.join("; ")))
}

fn count_lines(path: &Path) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 1 << 16];
    let mut lines = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(lines);
        }
        lines += buffer[..read].iter().filter(|&&b| b == b'\n').count() as u64;
    }
}

fn first_line(path: &Path) -> std::io::Result<String> {
    let mut line = String::new();
    BufReader::new(File::open(path)?).read_line(&mut line)?;
    Ok(line.trim_end_matches('\n').to_owned())
}

fn keep_small(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    if std::fs::metadata(path)?.len() > KEEP_OUTPUT_BYTES {
        return Ok(None);
    }
    std::fs::read(path).map(Some)
}

fn number_word(n: usize) -> String {
    const WORDS: [&str; 13] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve",
    ];
    WORDS
        .get(n)
        .map_or_else(|| n.to_string(), |w| (*w).to_owned())
}
