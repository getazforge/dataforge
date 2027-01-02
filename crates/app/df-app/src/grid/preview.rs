//! The statements a submit would send, to read before sending or dropping the idea.

use df_core::grid::Dml;
use df_driver_api::Param;
use df_sql::{Dialect, quote};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::GridPanel;
use super::changes::Next;
use super::editor::Then;
use crate::dialog::{DialogBody, open_dialog};
use crate::visible::visible;

/// How much of a value is shown, in bytes: a cell can hold a whole file.
const MAX_VALUE: usize = 1_000;

struct PreviewView {
    statements: Vec<SharedString>,
    panel: WeakEntity<GridPanel>,
}

impl GridPanel {
    /// Asks for the statements; [`Self::show_preview`] shows them once they are here.
    pub(super) fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editor(Then::Grid, window, cx);
        self.table.update(cx, |state, cx| {
            state.delegate_mut().run(Next::Preview, cx);
        });
    }

    pub(super) fn show_preview(
        &mut self,
        statements: &[Dml],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let statements = statements
            .iter()
            .map(|dml| visible(&written(dml)).into_owned().into())
            .collect();
        let panel = cx.weak_entity();
        let view = cx.new(|_| PreviewView { statements, panel });
        open_dialog("Pending changes".into(), &view, window, cx);
    }
}

/// The statement, and under it the values bound to its placeholders, in order.
fn written(dml: &Dml) -> String {
    if dml.params.is_empty() {
        return dml.sql.clone();
    }
    let values: Vec<_> = dml.params.iter().map(shown).collect();
    format!("{}\n-- {}", dml.sql, values.join(", "))
}

fn shown(param: &Option<Param>) -> String {
    match param {
        None => "NULL".into(),
        Some(Param::Text(text)) => {
            let start = &text[..text.floor_char_boundary(MAX_VALUE)];
            cut(quote::literal(start), start.len() < text.len())
        }
        Some(Param::Bytes(bytes)) => {
            let start = &bytes[..bytes.len().min(MAX_VALUE)];
            let hex = quote::binary(Dialect::SqlServer, start);
            cut(hex, start.len() < bytes.len())
        }
    }
}

/// `value`, marked when there is more of it.
fn cut(value: String, more: bool) -> String {
    if more { format!("{value} …") } else { value }
}

impl DialogBody for PreviewView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn is_running(&self) -> bool {
        false
    }

    // Submit closes the dialog first; its failure shows above the grid.
    fn failed(&mut self, _: String, _: &mut Context<Self>) {}

    fn width() -> Option<Pixels> {
        Some(px(640.))
    }
}

impl Render for PreviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let statements = self.statements.iter().enumerate().map(|(index, text)| {
            div()
                .id(SharedString::from(format!("statement-{index}")))
                .test_support()
                .role(Role::Label)
                .aria_label(text.clone())
                .child(text.clone())
        });
        let cancel = Button::new("preview-cancel")
            .label("Cancel")
            .on_click(|_, window, cx| window.close_dialog(cx));
        let submit = Button::new("preview-submit")
            .label("Submit")
            .primary()
            .on_click(cx.listener(|this, _, window, cx| {
                window.close_dialog(cx);
                // The panel is gone only with its window.
                let _ = this.panel.update(cx, |panel, cx| panel.submit(window, cx));
            }));
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("preview-statements")
                    .gap_2()
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .font_family(cx.theme().mono_font_family.clone())
                    .children(statements),
            )
            .child(h_flex().gap_2().justify_end().child(cancel).child(submit))
    }
}
