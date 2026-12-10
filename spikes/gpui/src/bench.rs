//! Scripted scenarios: each step changes what is on screen, then GPUI's frame
//! trace gives the cost of every frame drawn meanwhile.

use std::time::{Duration, Instant};

use anyhow::Result;
use gpui_kit::profiler::{FrameEvent, FrameTimingCollector};
use gpui_kit::*;

use crate::explorer::ExplorerPanel;
use crate::grid::ROWS;
use crate::workspace::Workspace;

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
}

impl Scenario {
    pub fn from_args() -> Option<Self> {
        let mut args = std::env::args().skip_while(|arg| arg != "--bench").skip(1);
        let scenario = match args.next()?.as_str() {
            "grid-scroll" => Self::GridScroll,
            "grid-jump" => Self::GridJump,
            "tree" => Self::Tree,
            "typing" => Self::Typing,
            other => panic!("unknown scenario {other}; use grid-scroll, grid-jump, tree or typing"),
        };
        Some(scenario)
    }
}

pub async fn run(scenario: Scenario, workspace: WeakEntity<Workspace>, cx: &mut AsyncWindowContext) -> Result<()> {
    cx.background_executor().timer(WARM_UP).await;
    if matches!(scenario, Scenario::Typing) {
        workspace.update_in(cx, |ws, window, cx| {
            ws.console.update(cx, |console, cx| console.editor.update(cx, |e, cx| e.focus(window, cx)))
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
    let build_ms = workspace.update(cx, |ws, cx| ws.explorer.read(cx).build_time.as_secs_f64() * 1000.0)?;
    println!(
        "scenario={scenario:?} steps={STEPS} visible={visible_before}/{visible_after} {report} rss_before_mb={:.0} rss_after_mb={:.0} tree_nodes={} tree_build_ms={build_ms:.0} grid_rows={ROWS}",
        rss_before,
        rss_mb(),
        ExplorerPanel::node_count(),
    );
    cx.update(|_, cx| cx.quit())?;
    Ok(())
}

fn apply(scenario: Scenario, step: usize, ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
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
        Scenario::Typing => {
            let editor = ws.console.read(cx).editor.clone();
            let ch = TYPED.chars().nth(step % TYPED.len()).unwrap_or(' ');
            editor.update(cx, |editor, cx| editor.insert(ch.to_string(), window, cx));
        }
    }
}

struct Report {
    frames: usize,
    fps: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

impl Report {
    fn from_events(events: &[FrameEvent], elapsed: Duration) -> Self {
        let mut draws: Vec<f64> = events
            .iter()
            .filter_map(|event| match event {
                FrameEvent::Draw(timing) => Some(timing.draw_duration().as_secs_f64() * 1000.0),
                FrameEvent::Present(_) => None,
            })
            .collect();
        draws.sort_by(f64::total_cmp);
        let at = |q: f64| draws.get(((draws.len() as f64 - 1.0) * q).round() as usize).copied().unwrap_or(0.0);
        let presented = events.iter().filter(|e| matches!(e, FrameEvent::Present(_))).count();
        Self {
            frames: draws.len(),
            fps: presented as f64 / elapsed.as_secs_f64(),
            p50: at(0.50),
            p95: at(0.95),
            p99: at(0.99),
            max: draws.last().copied().unwrap_or(0.0),
        }
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "frames={} presented_fps={:.1} draw_ms_p50={:.2} p95={:.2} p99={:.2} max={:.2}",
            self.frames, self.fps, self.p50, self.p95, self.p99, self.max
        )
    }
}

/// Resident memory of this process, from `/proc` (Linux only; 0 elsewhere).
fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))
                .and_then(|value| value.trim().trim_end_matches("kB").trim().parse::<f64>().ok())
        })
        .map_or(0.0, |kb| kb / 1024.0)
}
