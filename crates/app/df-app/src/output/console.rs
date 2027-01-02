//! The output of one console: its messages log, the result tabs of its last run and
//! the last plan it asked for.

use std::time::SystemTime;

use df_core::plan::Plan;
use df_core::query::ResultTabs;
use df_driver_api::{Engine, ExecOutcome};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::*;

use super::log::{self, LogEntry, MessagesLog, Outcome};
use super::plan::PlanView;
use crate::backend::{Backend, PlanReport, RunReport};
use crate::grid::{GridPanel, SelectionSummary};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Messages,
    Result(usize),
    Plan,
}

pub struct ConsoleOutput {
    log: MessagesLog,
    results: ResultTabs,
    /// A run's results are added after the tabs there are, instead of replacing them.
    results_in_new_tabs: bool,
    view: View,
    /// The last plan; `None` until one arrives.
    plan: Option<Entity<PlanView>>,
    /// Runs and explains sent and not yet answered.
    running: usize,
    list: ListState,
    grid: Entity<GridPanel>,
}

impl ConsoleOutput {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let grid = cx.new(|cx| GridPanel::new(backend, window, cx));
        // Its selection is summed up outside the dock.
        cx.observe(&grid, |_, _, cx| cx.notify()).detach();
        Self {
            log: MessagesLog::default(),
            results: ResultTabs::default(),
            results_in_new_tabs: false,
            view: View::default(),
            plan: None,
            running: 0,
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            grid,
        }
    }

    /// The console goes on with another source.
    pub fn follow_source(&mut self, backend: &Backend, cx: &mut Context<Self>) {
        self.grid
            .update(cx, |grid, cx| grid.follow_source(backend, cx));
    }

    #[cfg(test)]
    pub fn log(&self) -> &MessagesLog {
        &self.log
    }

    pub fn results(&self) -> &ResultTabs {
        &self.results
    }

    pub fn results_in_new_tabs(&self) -> bool {
        self.results_in_new_tabs
    }

    pub fn set_results_in_new_tabs(&mut self, on: bool, cx: &mut Context<Self>) {
        self.results_in_new_tabs = on;
        cx.notify();
    }

    pub fn toggle_results_in_new_tabs(&mut self, cx: &mut Context<Self>) {
        self.results_in_new_tabs = !self.results_in_new_tabs;
        cx.notify();
    }

    /// Whether a run or an explain was sent and not yet answered.
    pub fn is_running(&self) -> bool {
        self.running > 0
    }

    pub fn plan(&self) -> Option<&Entity<PlanView>> {
        self.plan.as_ref()
    }

    pub fn engine(&self, cx: &App) -> Engine {
        self.grid.read(cx).engine(cx)
    }

    fn source_name(&self, cx: &App) -> String {
        self.grid.read(cx).source_name(cx)
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// Of the result on screen.
    pub fn selection_summary(&self, cx: &App) -> Option<SelectionSummary> {
        matches!(self.view, View::Result(_))
            .then(|| self.grid.read(cx).selection_summary().cloned())
            .flatten()
    }

    pub fn select(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        if let View::Result(ix) = view
            && let Some(tab) = self.results.tabs().get(ix)
        {
            self.grid
                .update(cx, |grid, cx| grid.show_result(&tab.rows, cx));
        }
        cx.notify();
    }

    pub fn toggle_pin(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.results.is_pinned(ix) {
            self.results.unpin(ix);
        } else {
            self.results.pin(ix);
        }
        cx.notify();
    }

    /// Closing the result on screen shows the one that takes its place, the one before
    /// when it was the last, or the messages when none is left.
    pub fn close_result(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.results.close(ix);
        match self.view {
            View::Result(shown) if shown == ix => {
                let last = self.results.tabs().len().checked_sub(1);
                let view = last.map_or(View::Messages, |last| View::Result(ix.min(last)));
                self.select(view, cx);
            }
            // The same result, one place to the left: the grid already has it.
            View::Result(shown) if shown > ix => self.view = View::Result(shown - 1),
            _ => {}
        }
        cx.notify();
    }

    /// Records the answer to a run of `sql` when it arrives.
    pub fn await_run(
        &mut self,
        sql: String,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.running += 1;
        cx.notify();
        // The console may be on another source by the end.
        let source = self.source_name(cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The console may have closed while it ran.
            let _ = this.update(cx, |this, cx| this.finish(&source, &sql, answer, cx));
        })
        .detach();
    }

    /// Shows the plan of `sql` when it arrives; a failure is logged as a run's is.
    pub fn await_plan(
        &mut self,
        sql: String,
        answer: impl Future<Output = Result<PlanReport, String>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.running += 1;
        cx.notify();
        let source = self.source_name(cx);
        cx.spawn_in(window, async move |this, cx| {
            let plan = answer
                .await
                .and_then(|report| report.plan.map_err(|err| err.to_string()));
            // The console may have closed while it ran.
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_plan(&source, &sql, plan, window, cx)
            });
        })
        .detach();
    }

    fn finish_plan(
        &mut self,
        source: &str,
        sql: &str,
        plan: Result<Plan, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.running -= 1;
        match plan {
            Ok(Plan { text, tree }) => {
                // Without its tree the plan is still worth reading as text.
                let tree = match tree {
                    Ok(root) => Some(root),
                    Err(error) => {
                        self.log_failure(source, sql, error.to_string());
                        None
                    }
                };
                self.plan = Some(cx.new(|cx| PlanView::new(text, tree, window, cx)));
                self.select(View::Plan, cx);
            }
            Err(error) => {
                self.log_failure(source, sql, error);
                self.select(View::Messages, cx);
            }
        }
    }

    fn log_failure(&mut self, source: &str, sql: &str, error: String) {
        let logged = self.log.entries().len();
        self.log
            .record_failure(SystemTime::now(), source, sql, error);
        self.list_entries_from(logged);
    }

    /// Logs something done outside a run; a failure brings the messages on screen.
    pub fn record_action(&mut self, action: &str, error: Option<String>, cx: &mut Context<Self>) {
        let failed = error.is_some();
        let logged = self.log.entries().len();
        let source = self.source_name(cx);
        self.log
            .record_action(SystemTime::now(), &source, action, error);
        self.list_entries_from(logged);
        if failed {
            self.select(View::Messages, cx);
        }
        cx.notify();
    }

    /// Adds the log's entries from `logged` on to the list, and reveals the last.
    fn list_entries_from(&mut self, logged: usize) {
        let added = self.log.entries().len() - logged;
        self.list.splice(logged..logged, added);
        if added > 0 {
            self.list.scroll_to_reveal_item(logged + added - 1);
        }
    }

    /// A run's rows replace the unpinned result tabs, or add to all of them when the
    /// console asks for new ones; a run without rows leaves them.
    fn finish(
        &mut self,
        source: &str,
        sql: &str,
        answer: Result<RunReport, String>,
        cx: &mut Context<Self>,
    ) {
        self.running -= 1;
        let logged = self.log.entries().len();
        let mut view = View::Messages;
        match answer {
            Ok(report) => {
                self.log.record(source, &report);
                let failed = report.run.failed() > 0;
                let has_rows = report
                    .run
                    .statements
                    .iter()
                    .any(|result| matches!(result.outcome, Ok(ExecOutcome::Rows(_))));
                if has_rows {
                    if !self.results_in_new_tabs {
                        self.results.close_unpinned();
                    }
                    // Each result set of one run has its own tab in both cases.
                    for result in report.run.statements {
                        self.results.show(result, true);
                    }
                    if !failed {
                        view = View::Result(self.results.tabs().len() - 1);
                    }
                }
            }
            Err(error) => self
                .log
                .record_failure(SystemTime::now(), source, sql, error),
        }
        self.list_entries_from(logged);
        self.select(view, cx);
    }

    fn messages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let entries = list(self.list.clone(), move |ix, _, cx| {
            entry_row(ix, &this.read(cx).log.entries()[ix], cx)
        });
        let running = self.is_running().then(|| {
            div()
                .px_2()
                .text_color(cx.theme().muted_foreground)
                .child("Running…")
        });
        v_flex()
            .size_full()
            .text_sm()
            .font_family(cx.theme().mono_font_family.clone())
            .child(entries.flex_1())
            .children(running)
    }
}

fn entry_row(ix: usize, entry: &LogEntry, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let timing = [
        log::row_count(&entry.outcome),
        entry.elapsed.map(log::duration),
    ];
    let header = h_flex()
        .gap_3()
        .child(div().text_color(muted).child(log::clock(entry.started)))
        .children((!entry.source.is_empty()).then(|| {
            div()
                .flex_shrink_0()
                .text_color(muted)
                .child(entry.source.clone())
        }))
        .child(div().min_w_0().truncate().child(entry.statement.clone()))
        .child(
            div()
                .flex_shrink_0()
                .text_color(muted)
                .child(timing.into_iter().flatten().collect::<Vec<_>>().join(" · ")),
        );
    let notices = entry
        .notices
        .iter()
        .map(|notice| div().pl_4().child(notice.clone()));
    let error = match &entry.outcome {
        Outcome::Failed(error) => Some(
            div()
                .pl_4()
                .text_color(cx.theme().danger)
                .child(error.clone()),
        ),
        _ => None,
    };
    v_flex()
        .id(("log-entry", ix))
        .test_support()
        .w_full()
        .px_2()
        .py_0p5()
        .child(header)
        .children(notices)
        .children(error)
        .children(
            entry
                .summary
                .clone()
                .map(|summary| div().pl_4().text_color(muted).child(summary)),
        )
        .into_any_element()
}

impl Render for ConsoleOutput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.view {
            View::Plan => div()
                .size_full()
                .children(self.plan.clone())
                .into_any_element(),
            View::Messages => self.messages(cx).into_any_element(),
            View::Result(_) => self.grid.clone().into_any_element(),
        }
    }
}
