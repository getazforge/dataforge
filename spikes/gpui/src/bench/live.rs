//! The live scenario: the window drives the real core against `dfaudit-pg-a`. It lists
//! the schemas, expands one, pages through a table, then measures the frames drawn
//! while `select pg_sleep(5)` runs and the user keeps typing, stops a long query and
//! shows a server error. Each phase prints one line.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gpui_kit::profiler::FrameTimingCollector;
use gpui_kit::*;

use super::report::{Report, rss_mb};
use super::{STEP_INTERVAL, type_char};
use crate::grid::Status;
use crate::workspace::Workspace;

const SCHEMA: &str = "sales";
const TABLE: &str = "orders";
const SCROLL_STEPS: usize = 400;
const ROWS_PER_STEP: usize = 10;
const TIMEOUT: Duration = Duration::from_secs(60);
/// How long Stop waits after Run, so the statement is surely on the server.
const STOP_AFTER: Duration = Duration::from_secs(1);
/// How long a final state stays on screen, so a screen capture can see it.
const HOLD: Duration = Duration::from_millis(1500);

pub async fn run(workspace: WeakEntity<Workspace>, cx: &mut AsyncWindowContext) -> Result<()> {
    wait(&workspace, cx, |ws, cx| {
        !ws.explorer.read(cx).schema_names().is_empty()
    })
    .await?;
    let schemas = workspace.update(cx, |ws, cx| ws.explorer.read(cx).schema_names())?;
    println!("phase=schemas schemas={}", schemas.join(","));

    workspace.update(cx, |ws, cx| {
        ws.explorer.update(cx, |e, cx| e.expand_schema(SCHEMA, cx))
    })?;
    wait(&workspace, cx, |ws, cx| {
        ws.explorer.read(cx).is_listed(SCHEMA)
    })
    .await?;
    let nodes = workspace.update(cx, |ws, cx| {
        let tree = ws.explorer.read(cx).tree.read(cx);
        (0..).take_while(|ix| tree.entry(*ix).is_some()).count()
    })?;
    println!("phase=expand schema={SCHEMA} visible_nodes={nodes}");

    workspace.update(cx, |ws, cx| {
        ws.grid.update(cx, |g, cx| g.open_table(SCHEMA, TABLE, cx))
    })?;
    wait(&workspace, cx, |ws, cx| !is_busy(ws, cx)).await?;
    println!(
        "phase=open table={SCHEMA}.{TABLE} {}",
        grid_state(&workspace, cx)?
    );

    scroll_table(&workspace, cx).await?;
    run_while_typing(&workspace, cx).await?;
    stop_long_query(&workspace, cx).await?;

    run_statement(&workspace, cx, "select * from no_such_table").await?;
    wait(&workspace, cx, |ws, cx| !is_busy(ws, cx)).await?;
    println!("phase=error {}", grid_state(&workspace, cx)?);
    cx.background_executor().timer(HOLD).await;

    run_statement(&workspace, cx, "select * from sales.customers order by id").await?;
    wait(&workspace, cx, |ws, cx| !is_busy(ws, cx)).await?;
    println!("phase=query {}", grid_state(&workspace, cx)?);
    cx.background_executor().timer(HOLD).await;
    Ok(())
}

/// Scrolls down the table, reading pages as the grid nears its end, then jumps back
/// to the top, whose page was dropped by then and is read again.
async fn scroll_table(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let mut collector = FrameTimingCollector::new();
    let started = Instant::now();
    let mut gaps = StepGaps::default();
    for step in 0..SCROLL_STEPS {
        workspace.update(cx, |ws, cx| {
            let table = ws.grid.read(cx).table.clone();
            table.update(cx, |table, cx| {
                table.scroll_to_row(step * ROWS_PER_STEP, cx)
            });
        })?;
        cx.background_executor().timer(STEP_INTERVAL).await;
        gaps.step();
    }
    let report = Report::from_events(&collector.collect_unseen(), started.elapsed());
    println!(
        "phase=scroll {report} {gaps} {}",
        grid_state(workspace, cx)?
    );

    workspace.update(cx, |ws, cx| {
        let table = ws.grid.read(cx).table.clone();
        table.update(cx, |table, cx| table.scroll_to_row(0, cx));
    })?;
    wait(workspace, cx, |ws, cx| {
        first_cell(ws, cx).is_some_and(|cell| cell != "…")
    })
    .await?;
    let cell = workspace.update(cx, |ws, cx| first_cell(ws, cx))?;
    println!(
        "phase=back-to-top first_id={cell:?} {}",
        grid_state(workspace, cx)?
    );
    Ok(())
}

/// Runs `select pg_sleep(5)` from the console and keeps typing until it returns; every
/// frame drawn meanwhile is measured.
async fn run_while_typing(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let mut collector = FrameTimingCollector::new();
    run_statement(workspace, cx, "select pg_sleep(5)").await?;
    let started = Instant::now();
    let mut gaps = StepGaps::default();
    let mut step = 0;
    while workspace.update(cx, |ws, cx| is_busy(ws, cx))? {
        if started.elapsed() > TIMEOUT {
            bail!("pg_sleep(5) did not return");
        }
        workspace.update_in(cx, |ws, window, cx| type_char(step, ws, window, cx))?;
        cx.background_executor().timer(STEP_INTERVAL).await;
        gaps.step();
        step += 1;
    }
    let report = Report::from_events(&collector.collect_unseen(), started.elapsed());
    println!(
        "phase=pg-sleep elapsed_ms={:.0} typed={step} {report} {gaps} rss_mb={:.0} {}",
        started.elapsed().as_secs_f64() * 1000.0,
        rss_mb(),
        grid_state(workspace, cx)?
    );
    Ok(())
}

async fn stop_long_query(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    run_statement(workspace, cx, "select pg_sleep(30)").await?;
    cx.background_executor().timer(STOP_AFTER).await;
    let stopped = Instant::now();
    workspace.update(cx, |ws, cx| {
        ws.console.update(cx, |console, _| console.stop())
    })?;
    wait(workspace, cx, |ws, cx| !is_busy(ws, cx)).await?;
    println!(
        "phase=stop ended_ms_after_stop={:.0} {}",
        stopped.elapsed().as_secs_f64() * 1000.0,
        grid_state(workspace, cx)?
    );
    Ok(())
}

/// Puts `sql` in the console with the caret at its end and presses Run.
async fn run_statement(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
    sql: &str,
) -> Result<()> {
    workspace.update_in(cx, |ws, window, cx| {
        let editor = ws.console.read(cx).editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_value(format!("{sql};\n"), window, cx);
            editor.set_selected_range(sql.len()..sql.len(), cx);
        });
        ws.console.update(cx, |console, cx| console.run(cx));
    })?;
    Ok(())
}

async fn wait(
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
    done: impl Fn(&Workspace, &App) -> bool,
) -> Result<()> {
    let started = Instant::now();
    while !workspace.update(cx, |ws, cx| done(ws, cx))? {
        if started.elapsed() > TIMEOUT {
            bail!("timed out; {}", grid_state(workspace, cx)?);
        }
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    Ok(())
}

fn is_busy(ws: &Workspace, cx: &App) -> bool {
    ws.grid.read(cx).table.read(cx).delegate().is_busy()
}

fn first_cell(ws: &Workspace, cx: &App) -> Option<String> {
    let (_, rows) = ws.grid.read(cx).table.read(cx).dump_range(0..1, cx);
    rows.first().and_then(|row| row.first()).cloned()
}

fn grid_state(workspace: &WeakEntity<Workspace>, cx: &mut AsyncWindowContext) -> Result<String> {
    workspace.update(cx, |ws, cx| {
        let delegate = ws.grid.read(cx).table.read(cx).delegate();
        let status = match &delegate.status {
            Status::Idle(text) => format!("ok:{text:?}"),
            Status::Busy(action) => format!("busy:{action:?}"),
            Status::Error(message) => format!("error:{message:?}"),
        };
        let rows = delegate
            .table_rows()
            .map(|(held, read, more)| format!(" held_rows={held} read_rows={read} more={more}"))
            .unwrap_or_default();
        format!("grid={:?} status={status}{rows}", delegate.title)
    })
}

/// The longest wait between two steps: a UI thread blocked on I/O would show here.
#[derive(Default)]
struct StepGaps {
    last: Option<Instant>,
    max: Duration,
}

impl StepGaps {
    fn step(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last {
            self.max = self.max.max(now - last);
        }
        self.last = Some(now);
    }
}

impl std::fmt::Display for StepGaps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "step_gap_max_ms={:.1}", self.max.as_secs_f64() * 1000.0)
    }
}
