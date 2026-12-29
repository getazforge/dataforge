//! Sending the pending changes, which a production data source is asked about first.

use gpui_kit::*;

use super::GridPanel;
use super::changes::Next;
use super::editor::Then;
use super::switch::TableName;
use crate::production::{self, Question};

impl GridPanel {
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submit_then(None, window, cx);
    }

    /// Submits, then shows `to` once the server has kept the changes.
    pub(super) fn submit_then_show(
        &mut self,
        to: TableName,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_then(Some(to), window, cx);
    }

    fn submit_then(&mut self, to: Option<TableName>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        let delegate = self.table.read(cx).delegate();
        let source = delegate.backend.source_name();
        // A change still being staged is not counted as pending yet.
        let changed = delegate.pending > 0 || delegate.is_applying();
        let asked = self
            .table_name(cx)
            .filter(|_| changed && production::is_production(&source, cx));
        let Some(table) = asked else {
            return self.send_changes(to, cx);
        };
        let panel = cx.weak_entity();
        let send = move |_: &mut Window, cx: &mut App| {
            // The panel is gone only with its window.
            let _ = panel.update(cx, |panel, cx| panel.send_changes(to.clone(), cx));
        };
        let question = Question::production(&source, format!("Changes to {table}"));
        production::ask(question, send, window, cx);
    }

    fn send_changes(&mut self, to: Option<TableName>, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().run(Next::Submit(to), cx);
        });
    }
}
