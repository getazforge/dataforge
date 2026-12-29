//! The compare tab, and the button that compares one result of a console with another.

use df_core::compare::data::DataDiff;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tab::Tab;
use gpui_kit::*;

use super::{ConsoleOutput, OutputPanel, Shown, View, tab};
use crate::data_transfer::{self, DiffView, ResultSide};

impl OutputPanel {
    /// Shows the differences a compare found, in place of the last one's.
    pub fn show_diff(
        &mut self,
        title: String,
        diff: DataDiff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.diff = Some(cx.new(|cx| DiffView::new(title, diff, window, cx)));
        self.shown = Shown::Diff;
        cx.notify();
    }

    fn close_diff(&mut self, cx: &mut Context<Self>) {
        self.diff = None;
        if self.shown == Shown::Diff {
            self.shown = Shown::Console;
        }
        cx.notify();
    }

    /// Compares the result on screen with another of the console's.
    pub(super) fn compare_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let output = self.console.as_ref()?.0.clone();
        let state = output.read(cx);
        let View::Result(shown) = state.view() else {
            return None;
        };
        let titles: Vec<String> = state
            .results()
            .tabs()
            .iter()
            .map(|tab| tab.title.clone())
            .collect();
        if self.shown != Shown::Console || titles.len() < 2 {
            return None;
        }
        let panel = cx.entity();
        let button = Button::new("compare-results")
            .icon(IconName::Columns2)
            .tooltip("Compare with")
            .dropdown_caret(true)
            .xsmall()
            .ghost();
        Some(button.dropdown_menu(move |menu, _, _| {
            let others = titles.iter().enumerate().filter(|(ix, _)| *ix != shown);
            others.fold(menu.scrollable(true), |menu, (ix, title)| {
                let (panel, output) = (panel.clone(), output.clone());
                let item = PopupMenuItem::new(title.clone());
                menu.item(item.on_click(move |_, window, cx| {
                    compare_results(&output, (shown, ix), panel.clone(), window, cx);
                }))
            })
        }))
    }
}

pub(super) fn diff_tab(diff: &Entity<DiffView>, cx: &mut Context<OutputPanel>) -> Tab {
    let close = Button::new("close-diff")
        .icon(IconName::Close)
        .tooltip("Close compare")
        .xsmall()
        .ghost()
        .tab_stop(false)
        .on_click(cx.listener(|this, _, _, cx| {
            // The click would otherwise also select the tab being closed.
            cx.stop_propagation();
            this.close_diff(cx);
        }));
    tab(IconName::Columns2, diff.read(cx).title()).suffix(close)
}

fn compare_results(
    output: &Entity<ConsoleOutput>,
    (left, right): (usize, usize),
    panel: Entity<OutputPanel>,
    window: &mut Window,
    cx: &mut App,
) {
    let side = |ix: usize| {
        let state = output.read(cx);
        let tab = state.results().tabs().get(ix)?;
        Some(ResultSide {
            title: tab.title.clone(),
            engine: state.engine(cx),
            rows: tab.rows.clone(),
        })
    };
    if let (Some(left), Some(right)) = (side(left), side(right)) {
        data_transfer::compare_loaded(left, right, panel, window, cx);
    }
}
