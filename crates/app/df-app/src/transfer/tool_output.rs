//! A tool that runs outside the app: its command line and what it says, in the output
//! dock, and how it ended.

use std::future::Future;
use std::sync::Arc;

use df_core::dump::ToolRun;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use super::Transfer;
use crate::form_layout::line;
use crate::icons::icon_button;
use crate::notifications::{Level, Notice, notify};
use crate::output::OutputPanel;
use crate::tasks;

/// Drawn beyond what is on screen.
const OVERDRAW: Pixels = px(200.);
/// Lines shown at once when a tool says many.
const BATCH: usize = 1_000;

/// A tool about to run.
pub struct Tool<R> {
    pub transfer: Transfer,
    /// The file it writes or reads, by name.
    pub file: String,
    pub command_line: String,
    /// Each line it writes, until it ends.
    pub messages: UnboundedReceiver<String>,
    /// How it ended. Dropped, it ends the tool.
    pub run: R,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Status {
    Running,
    Done,
    Stopped,
    Failed(SharedString),
}

pub struct ToolOutput {
    title: SharedString,
    status: Status,
    /// The command line, then what the tool said.
    lines: Vec<SharedString>,
    list: ListState,
    stop: Arc<Notify>,
}

impl ToolOutput {
    fn new(title: String, command_line: String, stop: Arc<Notify>) -> Self {
        let list = ListState::new(1, ListAlignment::Top, OVERDRAW);
        // The last line stays in sight until the user scrolls up.
        list.set_follow_mode(FollowMode::Tail);
        Self {
            title: title.into(),
            status: Status::Running,
            lines: vec![command_line.into()],
            list,
            stop,
        }
    }

    pub fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn add(&mut self, lines: impl IntoIterator<Item = String>, cx: &mut Context<Self>) {
        let before = self.lines.len();
        self.lines.extend(lines.into_iter().map(SharedString::from));
        let added = self.lines.len() - before;
        if added > 0 {
            self.list.splice(before..before, added);
            cx.notify();
        }
    }

    fn end(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    fn copy(&self, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.lines.join("\n")));
    }
}

/// Runs `tool` among the running tasks, with a tab in `output`, and tells how it ended.
pub fn run_tool(
    tool: Tool<impl Future<Output = Result<ToolRun, String>> + 'static>,
    output: &Entity<OutputPanel>,
    cx: &mut App,
) {
    let Tool {
        transfer,
        file,
        command_line,
        mut messages,
        run,
    } = tool;
    let [running, done, _] = transfer.titles();
    let title = format!("{running} {file}");
    let stop = Arc::new(Notify::new());
    let view = cx.new(|_| ToolOutput::new(title.clone(), command_line, stop.clone()));
    output.update(cx, |output, cx| output.show_tool(view.clone(), cx));

    let shown = view.clone();
    let told = cx.spawn(async move |cx| {
        let mut lines = Vec::new();
        while messages.recv_many(&mut lines, BATCH).await > 0 {
            shown.update(cx, |view, cx| view.add(lines.drain(..), cx));
        }
    });
    let stopped = stop.clone();
    let ended = async move {
        tokio::select! {
            run = run => Some(run),
            () = stopped.notified() => None,
        }
    };
    let ended = tasks::track(title, move |_| stop.notify_one(), ended, cx);
    cx.spawn(async move |cx| {
        let ended = ended.await;
        if ended.is_some() {
            // All it said comes before how it ended.
            told.await;
        }
        cx.update(|cx| {
            let failure = match ended {
                // The user asked for it to end.
                None => return view.update(cx, |view, cx| view.end(Status::Stopped, cx)),
                Some(Ok(run)) => {
                    view.update(cx, |view, cx| view.add(run.notes(), cx));
                    failure_of(&run)
                }
                Some(Err(error)) => Some((error.clone(), error)),
            };
            let (status, notice) = match failure {
                None => {
                    let notice = Notice::new(Level::Success, format!("{done} {file}"));
                    (Status::Done, notice)
                }
                Some((status, why)) => (Status::Failed(status.into()), transfer.failed(why)),
            };
            view.update(cx, |view, cx| view.end(status, cx));
            notify(notice, cx);
        });
    })
    .detach();
}

/// How a run failed, and the reason the tool gave last.
fn failure_of(run: &ToolRun) -> Option<(String, String)> {
    let status = match run.exit_code {
        Some(0) => return None,
        Some(code) => format!("Exited with code {code}"),
        None => "Ended by a signal".to_owned(),
    };
    let mut said = run.stderr.lines().rev();
    let why = said.find(|line| !line.trim().is_empty());
    let why = why.map_or_else(|| status.clone(), str::to_owned);
    Some((status, why))
}

impl Render for ToolOutput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger, border) = (theme.muted_foreground, theme.danger, theme.border);
        let font = theme.mono_font_family.clone();
        let (status, color) = match &self.status {
            Status::Running => ("Running…".into(), muted),
            Status::Done => ("Done".into(), theme.foreground),
            Status::Stopped => ("Stopped".into(), muted),
            Status::Failed(why) => (why.clone(), danger),
        };
        let stop = (self.status == Status::Running).then(|| {
            Button::new("tool-stop")
                .label("Stop")
                .xsmall()
                .on_click(cx.listener(|this, _, _, _| this.stop.notify_one()))
        });
        let copy = icon_button("tool-copy", IconName::Copy, "Copy output")
            .xsmall()
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
        let this = cx.entity();
        let lines = list(self.list.clone(), move |ix, _, cx| {
            let text = this.read(cx).lines[ix].clone();
            let text = div().w_full().px_2().child(text);
            match ix {
                0 => text.pb_1().text_color(muted).into_any_element(),
                _ => text.into_any_element(),
            }
        });
        v_flex()
            .size_full()
            .text_sm()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .border_b_1()
                    .border_color(border)
                    .child(line("tool-status", status).text_color(color))
                    .children(stop)
                    .child(copy),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family(font)
                    .child(lines.size_full()),
            )
    }
}
