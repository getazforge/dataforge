//! Another table takes the grid. While changes wait, the user says what becomes of
//! them first.

use std::fmt;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::GridPanel;
use crate::backend::Backend;
use crate::dialog::{DialogBody, open_dialog};

/// A table and the data source it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableName {
    pub source: Backend,
    pub schema: String,
    pub table: String,
}

impl fmt::Display for TableName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.schema, self.table)
    }
}

/// What the delegate asks of the panel about another table.
#[derive(Debug)]
pub enum Switch {
    Ask(TableName),
    Open(TableName),
    /// The rows of the table that the WHERE selects.
    Filtered(TableName, String),
}

struct SwitchView {
    question: SharedString,
    to: TableName,
    panel: WeakEntity<GridPanel>,
}

impl GridPanel {
    /// Shows the table `to`, asking first when that would drop changes. The open table
    /// itself is left as it is while it has any.
    pub fn open_table(&mut self, to: TableName, cx: &mut Context<Self>) {
        self.first_filter = None;
        self.switch_to(to, cx);
    }

    /// [`Self::open_table`], and only the rows that `filter` selects once it is open.
    pub fn open_filtered(&mut self, to: TableName, filter: String, cx: &mut Context<Self>) {
        self.first_filter = Some((to.clone(), (filter, String::new())));
        self.switch_to(to, cx);
    }

    fn switch_to(&mut self, to: TableName, cx: &mut Context<Self>) {
        let delegate = self.table.read(cx).delegate();
        if !delegate.has_unsent_changes() {
            self.show_table(&to, cx);
        } else if delegate.table_name.as_ref() != Some(&to) {
            self.table.update(cx, |state, cx| {
                state.delegate_mut().switch = Some(Switch::Ask(to));
                cx.notify();
            });
        } else if self.first_filter.is_some() {
            // Its changes stay while it is filtered, which the panel does once it is told.
            self.table.update(cx, |_, cx| cx.notify());
        }
    }

    /// The filter the open table was asked for with, once it can be applied.
    pub(super) fn take_first_filter(&mut self, cx: &App) -> Option<(String, String)> {
        let delegate = self.table.read(cx).delegate();
        let ready =
            |to: &TableName| delegate.table_name.as_ref() == Some(to) && delegate.can_reload();
        let (_, clauses) = self.first_filter.take_if(|(to, _)| ready(to))?;
        Some(clauses)
    }

    pub(super) fn follow(&mut self, switch: Switch, window: &mut Window, cx: &mut Context<Self>) {
        match switch {
            Switch::Open(to) => self.show_table(&to, cx),
            Switch::Ask(to) => self.ask(to, window, cx),
            Switch::Filtered(to, filter) => self.open_filtered(to, filter, cx),
        }
    }

    pub(super) fn show_table(&mut self, to: &TableName, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().open_table(to, cx);
            state.refresh(cx);
        });
    }

    fn ask(&mut self, to: TableName, window: &mut Window, cx: &mut Context<Self>) {
        let question = match &self.table.read(cx).delegate().table_name {
            Some(open) => format!("{open} has pending changes"),
            None => return,
        };
        let panel = cx.weak_entity();
        let view = cx.new(|_| SwitchView {
            question: question.into(),
            to,
            panel,
        });
        open_dialog("Pending changes".into(), &view, window, cx);
    }
}

impl DialogBody for SwitchView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn is_running(&self) -> bool {
        false
    }

    // Submit closes the dialog first; its failure shows above the grid.
    fn failed(&mut self, _: String, _: &mut Context<Self>) {}
}

impl Render for SwitchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = Button::new("switch-cancel")
            .label("Cancel")
            .on_click(|_, window, cx| window.close_dialog(cx));
        let discard = Button::new("switch-discard")
            .label("Discard")
            .on_click(cx.listener(|this, _, window, cx| {
                window.close_dialog(cx);
                // The panel is gone only with its window.
                let _ = this
                    .panel
                    .update(cx, |panel, cx| panel.show_table(&this.to, cx));
            }));
        let submit = Button::new("switch-submit")
            .label("Submit")
            .primary()
            .on_click(cx.listener(|this, _, window, cx| {
                window.close_dialog(cx);
                let to = this.to.clone();
                let _ = this
                    .panel
                    .update(cx, |panel, cx| panel.submit_then_show(to, window, cx));
            }));
        let question = div()
            .id("switch-question")
            .test_support()
            .role(Role::Label)
            .aria_label(self.question.clone())
            .child(self.question.clone());
        v_flex().gap_3().child(question).child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(cancel)
                .child(discard)
                .child(submit),
        )
    }
}
