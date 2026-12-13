//! Scripted scenarios: each step changes what is on screen, then GPUI's frame
//! trace gives the cost of every frame drawn meanwhile.

mod live;
mod report;

use std::time::{Duration, Instant};

use anyhow::Result;
use gpui_kit::profiler::FrameTimingCollector;
use gpui_kit::*;

use crate::explorer::ExplorerPanel;
use crate::grid::ROWS;
use crate::workspace::Workspace;
use report::{Report, rss_mb};

const WARM_UP: Duration = Duration::from_secs(2);
const STEPS: usize = 600;
/// Shorter than a 60 Hz frame, so every frame has new content to draw.
const STEP_INTERVAL: Duration = Duration::from_millis(8);
const TYPED: &str = "select id from table_00 where id = 1;\n";

#[derive(Clone, Copy, Debug)]
pub enum Scenario {
    /// Scroll the grid three rows per step.
    GridScroll,
    /// Jump to scattered rows across all 10 M.
    GridJump,
    /// Scroll the 100 000-node tree.
    Tree,
    /// Type into the console; identifiers open the completion menu.
    Typing,
    /// Drive the real core: browse, page through a table, run, stop and fail a query.
    Live,
}

impl Scenario {
    pub fn from_args() -> Option<Self> {
        let mut args = std::env::args().skip_while(|arg| arg != "--bench").skip(1);
        let scenario = match args.next()?.as_str() {
            "grid-scroll" => Self::GridScroll,
            "grid-jump" => Self::GridJump,
            "tree" => Self::Tree,
            "typing" => Self::Typing,
            "live" => Self::Live,
            other => {
                panic!("unknown scenario {other}; use grid-scroll, grid-jump, tree, typing or live")
            }
        };
        Some(scenario)
    }

    /// Every scenario but `live` measures the synthetic data.
    pub fn is_synthetic(self) -> bool {
        !matches!(self, Self::Live)
    }
}

pub async fn run(
    scenario: Scenario,
    workspace: WeakEntity<Workspace>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    cx.background_executor().timer(WARM_UP).await;
    if matches!(scenario, Scenario::Live) {
        live::run(workspace.clone(), cx).await?;
        cx.update(|_, cx| cx.quit())?;
        return Ok(());
    }
    if matches!(scenario, Scenario::Typing) {
        workspace.update_in(cx, |ws, window, cx| {
            ws.console.update(cx, |console, cx| {
                console.editor.update(cx, |e, cx| e.focus(window, cx))
            })
        })?;
    }
    let visible_before = workspace.update_in(cx, |_, window, _| window.is_visible())?;
    let rss_before = rss_mb();
    let mut collector = FrameTimingCollector::new();
    let started = Instant::now();
    for step in 0..STEPS {
        workspace.update_in(cx, |ws, window, cx| apply(scenario, step, ws, window, cx))?;
        cx.background_executor().timer(STEP_INTERVAL).await;
    }
    let elapsed = started.elapsed();
    let visible_after = workspace.update_in(cx, |_, window, _| window.is_visible())?;
    let report = Report::from_events(&collector.collect_unseen(), elapsed);
    let build_ms = workspace.update(cx, |ws, cx| {
        ws.explorer.read(cx).build_time.as_secs_f64() * 1000.0
    })?;
    println!(
        "scenario={scenario:?} steps={STEPS} visible={visible_before}/{visible_after} {report} rss_before_mb={:.0} rss_after_mb={:.0} tree_nodes={} tree_build_ms={build_ms:.0} grid_rows={ROWS}",
        rss_before,
        rss_mb(),
        ExplorerPanel::node_count(),
    );
    cx.update(|_, cx| cx.quit())?;
    Ok(())
}

fn apply(
    scenario: Scenario,
    step: usize,
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match scenario {
        Scenario::GridScroll => {
            let table = ws.grid.read(cx).table.clone();
            table.update(cx, |table, cx| table.scroll_to_row(step * 3, cx));
        }
        Scenario::GridJump => {
            let table = ws.grid.read(cx).table.clone();
            let row = step.wrapping_mul(7_919_993) % ROWS;
            table.update(cx, |table, cx| table.scroll_to_row(row, cx));
        }
        Scenario::Tree => {
            let tree = ws.explorer.read(cx).tree.clone();
            let ix = (step * 170) % ExplorerPanel::node_count();
            tree.update(cx, |tree, cx| {
                tree.scroll_to_item(ix, ScrollStrategy::Top);
                cx.notify();
            });
        }
        Scenario::Typing => type_char(step, ws, window, cx),
        Scenario::Live => {}
    }
}

/// Types the next character of a short statement into the console.
fn type_char(step: usize, ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let editor = ws.console.read(cx).editor.clone();
    let ch = TYPED.chars().nth(step % TYPED.len()).unwrap_or(' ');
    editor.update(cx, |editor, cx| editor.insert(ch.to_string(), window, cx));
}
