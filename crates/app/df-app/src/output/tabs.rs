//! The tabs of the output dock, and their buttons.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Selectable, Sizable, h_flex};
use gpui_kit::*;

use super::{ConsoleOutput, OutputPanel, Shown, View, tab};
use crate::backend::Backend;
use crate::engine_icon::engine_icon;

impl OutputPanel {
    /// Messages, each result and the plan of the console, then the table, the key, the
    /// compare, the rows an import skipped, the open sessions and the output of each tool.
    pub(super) fn tabs(&self, cx: &mut Context<Self>) -> TabBar {
        let mut tabs = Vec::new();
        let mut selected = None;
        let mut new_tabs_toggle = None;
        if let Some((output, _)) = &self.console {
            let state = output.read(cx);
            let result_tabs: Vec<(SharedString, bool)> = state
                .results()
                .tabs()
                .iter()
                .enumerate()
                .map(|(ix, tab)| (tab.title.clone().into(), state.results().is_pinned(ix)))
                .collect();
            let results = result_tabs.len();
            let has_plan = state.plan().is_some();
            selected = Some(match state.view() {
                View::Messages => 0,
                View::Result(ix) => ix + 1,
                View::Plan => results + 1,
            });
            new_tabs_toggle = Some(new_tabs_button(output, state.results_in_new_tabs()));
            tabs.push(tab(IconName::MessageSquareText, "Messages"));
            for (ix, (title, pinned)) in result_tabs.into_iter().enumerate() {
                let pin = pin_button(output, ix, pinned, cx);
                let close = close_button(output, ix, cx);
                let buttons = h_flex().child(pin).child(close);
                tabs.push(tab(IconName::Table2, title).suffix(buttons));
            }
            tabs.extend(has_plan.then(|| tab(IconName::ListTree, "Plan")));
        }
        let table = self.table.read(cx).table_name(cx);
        let table = table.zip(self.table_opened(cx).map(|open| &open.source));
        let key = self.key.read(cx);
        let key = key.key_name().map(|name| (name, key.source()));
        let mut after_console = Vec::new();
        for (shown, named) in [(Shown::Table, table), (Shown::Key, key)] {
            let Some((name, source)) = named else {
                continue;
            };
            if self.shown == shown {
                selected = Some(tabs.len());
            }
            after_console.push((tabs.len(), shown));
            tabs.push(source_tab(name, source, cx));
        }
        let diff = self.diff.as_ref();
        let diff = diff.map(|diff| (Shown::Diff, IconName::Columns2, diff.read(cx).title()));
        let refused = self.refused.as_ref().map(|rows| {
            let title = rows.read(cx).title();
            (Shown::Refused, IconName::TriangleAlert, title)
        });
        let sessions = self.sessions.as_ref();
        let sessions = sessions.map(|_| (Shown::Sessions, IconName::Plug, "Sessions".into()));
        let tools = self.tools.iter().map(|tool| {
            let shown = Shown::Tool(tool.entity_id());
            (shown, IconName::SquareTerminal, tool.read(cx).title())
        });
        let opened = [diff, refused, sessions].into_iter().flatten();
        let closable: Vec<_> = opened.chain(tools).collect();
        for (shown, icon, title) in closable {
            if self.shown == shown {
                selected = Some(tabs.len());
            }
            let close = close_shown_button(tabs.len(), shown, cx);
            after_console.push((tabs.len(), shown));
            tabs.push(tab(icon, title).suffix(close));
        }
        let mut bar = TabBar::new("output-tabs")
            .underline()
            .small()
            .children(tabs)
            .on_click(cx.listener(move |this, &ix, _, cx| {
                let shown = after_console.iter().find(|(at, _)| *at == ix);
                this.select(ix, shown.map_or(Shown::Console, |(_, shown)| *shown), cx);
            }));
        if let Some(toggle) = new_tabs_toggle {
            let compare = self.compare_button(cx);
            bar = bar.suffix(h_flex().children(compare).child(toggle));
        }
        match selected {
            Some(ix) => bar.selected_index(ix),
            None => bar,
        }
    }

    fn select(&mut self, ix: usize, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        if let Some((output, _)) = &self.console
            && shown == Shown::Console
        {
            output.update(cx, |output, cx| {
                let view = match ix.checked_sub(1) {
                    None => View::Messages,
                    Some(ix) if ix < output.results().tabs().len() => View::Result(ix),
                    // The only tab of a console after its results.
                    Some(_) => View::Plan,
                };
                output.select(view, cx);
            });
        }
        cx.notify();
    }
}

/// The tab of what is open on a source, which it names as the consoles' tabs do.
fn source_tab(name: SharedString, source: &Backend, cx: &App) -> Tab {
    let label = format!("{name} [{}]", source.source_name());
    Tab::new()
        .prefix(div().mr_1p5().child(engine_icon(source.engine(), cx)))
        .label(label)
}

/// Closes the last compare, the rows the last import skipped, the open sessions or a tool's
/// output, in the tab at `ix`.
fn close_shown_button(ix: usize, shown: Shown, cx: &mut Context<OutputPanel>) -> Button {
    Button::new(("close-shown", ix))
        .icon(IconName::Close)
        .tooltip("Close")
        .xsmall()
        .ghost()
        .tab_stop(false)
        .on_click(cx.listener(move |this, _, _, cx| {
            // The click would otherwise also select the tab being closed.
            cx.stop_propagation();
            this.close(shown, cx);
        }))
}

fn close_button(
    output: &Entity<ConsoleOutput>,
    ix: usize,
    cx: &mut Context<OutputPanel>,
) -> Button {
    let output = output.clone();
    Button::new(("close-result", ix))
        .icon(IconName::Close)
        .xsmall()
        .ghost()
        .tab_stop(false)
        .on_click(cx.listener(move |_, _, _, cx| {
            // The click would otherwise also select the tab being closed.
            cx.stop_propagation();
            output.update(cx, |output, cx| output.close_result(ix, cx));
        }))
}

fn pin_button(
    output: &Entity<ConsoleOutput>,
    ix: usize,
    pinned: bool,
    cx: &mut Context<OutputPanel>,
) -> Button {
    let output = output.clone();
    let (icon, tooltip) = if pinned {
        (IconName::PinOff, "Unpin tab")
    } else {
        (IconName::Pin, "Pin tab")
    };
    Button::new(("pin-result", ix))
        .icon(icon)
        .tooltip(tooltip)
        .xsmall()
        .ghost()
        .tab_stop(false)
        .on_click(cx.listener(move |_, _, _, cx| {
            // The click would otherwise also select the tab.
            cx.stop_propagation();
            output.update(cx, |output, cx| output.toggle_pin(ix, cx));
        }))
}

fn new_tabs_button(output: &Entity<ConsoleOutput>, on: bool) -> Button {
    let output = output.clone();
    Button::new("results-in-new-tabs")
        .icon(IconName::GalleryVerticalEnd)
        .tooltip("Open results in new tabs")
        .xsmall()
        .ghost()
        .selected(on)
        .on_click(move |_, _, cx| {
            output.update(cx, |output, cx| output.toggle_results_in_new_tabs(cx));
        })
}
