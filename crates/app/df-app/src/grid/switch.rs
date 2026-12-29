//! Another table takes the grid. While changes wait, the user says what becomes of
//! them first.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::GridPanel;
use super::changes::Next;
use super::editor::Then;
use crate::dialog::{DialogBody, open_dialog};

/// A table by schema and name.
pub type TableName = (String, String);

/// What the delegate asks of the panel about another table.
#[derive(Debug)]
pub enum Switch {
    Ask(TableName),
    Open(TableName),
}

struct SwitchView {
    question: SharedString,
    to: TableName,
    panel: WeakEntity<GridPanel>,
}

impl GridPanel {
    /// Shows `schema.table`, asking first when that would drop changes. The open table
    /// itself is left as it is while it has any.
    pub fn open_table(&mut self, schema: &str, table: &str, cx: &mut Context<Self>) {
        let to = (schema.to_owned(), table.to_owned());
        let delegate = self.table.read(cx).delegate();
        if !delegate.has_unsent_changes() {
            self.show_table(&to, cx);
        } else if delegate.table_name.as_ref() != Some(&to) {
            self.table.update(cx, |state, cx| {
                state.delegate_mut().switch = Some(Switch::Ask(to));
                cx.notify();
            });
        }
    }

    pub(super) fn follow(&mut self, switch: Switch, window: &mut Window, cx: &mut Context<Self>) {
        match switch {
            Switch::Open(to) => self.show_table(&to, cx),
            Switch::Ask(to) => self.ask(to, window, cx),
        }
    }

    fn show_table(&mut self, (schema, table): &TableName, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().open_table(schema, table, cx);
            state.refresh(cx);
        });
    }

    fn ask(&mut self, to: TableName, window: &mut Window, cx: &mut Context<Self>) {
        let question = match &self.table.read(cx).delegate().table_name {
            Some((schema, table)) => format!("{schema}.{table} has pending changes"),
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

    /// Submits, then shows `to` once the server has kept the changes.
    fn submit_then_show(&mut self, to: TableName, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().run(Next::Submit(Some(to)), cx);
        });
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
