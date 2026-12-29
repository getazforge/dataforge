//! The output dock: the focused console's messages, results and plan, and the table
//! opened from the explorer.

mod console;
pub(crate) mod log;
mod plan;
#[cfg(test)]
mod result_tabs_tests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
use crate::grid::{GridPanel, SelectionSummary};
pub use console::{ConsoleOutput, View};

pub struct OutputPanel {
    focus_handle: FocusHandle,
    /// The focused console's output, and the watch that redraws its tabs.
    console: Option<(Entity<ConsoleOutput>, Subscription)>,
    table: Entity<GridPanel>,
    /// Its schema and name, once one was opened.
    open_table: Option<(String, String)>,
    /// The table is on screen instead of the console's output.
    table_selected: bool,
}

impl OutputPanel {
    pub fn new(backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let engine = backend.engine();
        let table = cx.new(|cx| GridPanel::new(backend, engine, window, cx));
        cx.observe(&table, |_, _, cx| cx.notify()).detach();
        Self {
            focus_handle: cx.focus_handle(),
            console: None,
            table,
            open_table: None,
            table_selected: false,
        }
    }

    #[cfg(test)]
    pub fn console(&self) -> Option<&Entity<ConsoleOutput>> {
        self.console.as_ref().map(|(output, _)| output)
    }

    #[cfg(test)]
    pub fn grid(&self) -> &Entity<GridPanel> {
        &self.table
    }

    #[cfg(test)]
    pub fn table_selected(&self) -> bool {
        self.table_selected
    }

    /// The selected cells of the grid on screen in numbers, when they are several.
    pub fn selection_summary(&self, cx: &App) -> Option<SelectionSummary> {
        if self.table_selected {
            return self.table.read(cx).selection_summary().cloned();
        }
        let (console, _) = self.console.as_ref()?;
        console.read(cx).selection_summary(cx)
    }

    /// Follows the focus: another console's output replaces what is on screen.
    pub fn show_console(&mut self, output: Option<Entity<ConsoleOutput>>, cx: &mut Context<Self>) {
        let shown = self.console.as_ref().map(|(shown, _)| shown.entity_id());
        if shown == output.as_ref().map(Entity::entity_id) {
            return;
        }
        self.console = output.map(|output| {
            let subscription = cx.observe(&output, |_, _, cx| cx.notify());
            (output, subscription)
        });
        // With no console left, the table is all there is to show.
        self.table_selected =
            self.console.is_none() && self.table.read(cx).table_name(cx).is_some();
        cx.notify();
    }

    /// Brings the console's output back over the table, as a run does.
    pub fn reveal_console(&mut self, cx: &mut Context<Self>) {
        self.table_selected = false;
        cx.notify();
    }

    pub fn open_table(&mut self, schema: &str, table: &str, cx: &mut Context<Self>) {
        self.table
            .update(cx, |grid, cx| grid.open_table(schema, table, cx));
        self.open_table = Some((schema.to_owned(), table.to_owned()));
        self.table_selected = true;
        cx.notify();
    }

    /// The schema and name of the table opened last.
    pub fn table_opened(&self) -> Option<(&str, &str)> {
        let (schema, table) = self.open_table.as_ref()?;
        Some((schema, table))
    }

    /// Messages, each result and the plan of the console, then the table.
    fn tabs(&self, cx: &mut Context<Self>) -> TabBar {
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
        let table_index = tabs.len();
        let table_name = self.table.read(cx).table_name(cx);
        tabs.extend(table_name.map(|name| tab(IconName::Table2, name)));
        if self.table_selected {
            selected = Some(table_index);
        }
        let mut bar = TabBar::new("output-tabs")
            .underline()
            .small()
            .children(tabs)
            .on_click(cx.listener(move |this, &ix, _, cx| this.select(ix, table_index, cx)));
        if let Some(toggle) = new_tabs_toggle {
            bar = bar.suffix(toggle);
        }
        match selected {
            Some(ix) => bar.selected_index(ix),
            None => bar,
        }
    }

    fn select(&mut self, ix: usize, table_index: usize, cx: &mut Context<Self>) {
        self.table_selected = ix == table_index;
        if let Some((output, _)) = &self.console
            && !self.table_selected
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

fn tab(icon: IconName, label: impl Into<SharedString>) -> Tab {
    Tab::new()
        .prefix(Icon::new(icon).small().mr_1p5())
        .label(label)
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

impl EventEmitter<PanelEvent> for OutputPanel {}

impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for OutputPanel {
    fn panel_name(&self) -> &'static str {
        "OutputPanel"
    }
}

impl Panel for OutputPanel {
    /// The tabs share the row of the dock's own buttons.
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_tabs = self.console.is_some() || self.table.read(cx).table_name(cx).is_some();
        h_flex()
            .gap_4()
            .text_sm()
            .child(div().flex_none().child("Output"))
            // The tab bar's own line ends with it, so it is laid under the panel's.
            .children(has_tabs.then(|| {
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .top(px(1.))
                    .child(self.tabs(cx).pb(px(1.)))
            }))
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.table_selected {
            Some(self.table.clone().into_any_element())
        } else {
            self.console
                .as_ref()
                .map(|(output, _)| output.clone().into_any_element())
        };
        v_flex()
            .id("output")
            .test_support()
            .size_full()
            // Under the whole row of tabs, the dock's own buttons included.
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_h_0().children(body))
    }
}
