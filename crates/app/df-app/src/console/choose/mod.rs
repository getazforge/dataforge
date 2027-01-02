//! The list Execute and Explain open for a caret between statements: those around it, the
//! highlighted one framed in the text. The editor keeps the focus, as with its completion:
//! Up and Down move in the list, Enter (or Execute's chord, which the editor reads as it)
//! runs or explains as the list was opened for, Escape closes.

mod view;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    EditorState, RangeDecoration, RangeDecorationCollection, RopeExt,
};
use gpui_kit::*;

use super::ConsolePanel;

/// Between the list and the text left of it.
const GAP: Pixels = px(24.);

/// What to do with a statement, which starts at a byte of the editor's text.
pub(super) type OnStatement =
    fn(&mut ConsolePanel, String, usize, &mut Window, &mut Context<ConsolePanel>);

/// The list, while it is open.
pub(super) struct Choice {
    /// The view it was opened in, whose text it frames.
    view: Entity<EditorState>,
    /// The nearest to the caret first, each with the byte of the text where it starts.
    statements: Vec<(usize, String)>,
    highlighted: usize,
    then: OnStatement,
    /// Where the caret was, which the list is about and hangs from.
    caret: usize,
    at: Point<Pixels>,
    /// The view's scroll before a statement out of sight was brought into it.
    scroll: Point<Pixels>,
    frame: RangeDecorationCollection,
    _subscriptions: [Subscription; 2],
}

/// Where the list of `statements` hangs: under the line of the caret, and right of their
/// text, for the list not to cover what it frames.
fn beside(view: &EditorState, statements: &[(usize, String)]) -> Point<Pixels> {
    let bounds = |at: usize| view.range_to_bounds(&(at..at));
    // A caret scrolled out of sight leaves the list at the corner of the editor.
    let mut at = bounds(view.cursor()).map_or(view.input_bounds().origin, |b| b.bottom_left());
    for (start, sql) in statements {
        let mut end = *start;
        for line in sql.split('\n') {
            end += line.len();
            if let Some(line_end) = bounds(end) {
                at.x = at.x.max(line_end.right() + GAP);
            }
            end += 1;
        }
    }
    at
}

impl ConsolePanel {
    /// Lists `statements`, if there are any, at the caret of the editor in use, to do
    /// `then` with the one picked.
    pub(super) fn offer_statements(
        &mut self,
        statements: Vec<(usize, String)>,
        then: OnStatement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if statements.is_empty() {
            return;
        }
        let view = self.editor.clone();
        let (frame, caret, at, scroll) = view.update(cx, |view, cx| {
            view.dismiss_completion_overlay(cx);
            let caret = view.cursor();
            let at = beside(view, &statements);
            (
                view.create_range_decorations_collection(Vec::new(), cx),
                caret,
                at,
                view.scroll_offset(),
            )
        });
        let subscriptions = [
            cx.on_blur(&view.focus_handle(cx), window, |this, _, cx| {
                this.close_choice(cx);
            }),
            // The list is about the caret where it was.
            cx.observe(&view, |this, view, cx| {
                let cursor = view.read(cx).cursor();
                if this
                    .choice
                    .as_ref()
                    .is_some_and(|choice| choice.caret != cursor)
                {
                    this.close_choice(cx);
                }
            }),
        ];
        self.choice = Some(Choice {
            view,
            statements,
            highlighted: 0,
            then,
            caret,
            at,
            scroll,
            frame,
            _subscriptions: subscriptions,
        });
        self.highlight_choice(0, cx);
    }

    /// Frames the statement at `row` of the list, and scrolls to it if it is out of sight.
    fn highlight_choice(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(choice) = &mut self.choice else {
            return;
        };
        choice.highlighted = row;
        let (start, sql) = &choice.statements[row];
        let range = *start..start + sql.len();
        let color = cx.theme().primary;
        choice
            .frame
            .set(vec![RangeDecoration::new(range).with_color(color)], cx);
        choice.view.update(cx, |view, cx| {
            let line = view.text().offset_to_position(*start).line as usize;
            let hidden = view
                .visible_row_range()
                .is_some_and(|shown| !shown.contains(&line));
            if let (true, Some(height)) = (hidden, view.line_height()) {
                let x = view.scroll_offset().x;
                view.set_scroll_offset(point(x, -(height * line as f32)), cx);
            }
        });
        cx.notify();
    }

    /// Moves the highlight one row, and stays at the ends.
    fn step_choice(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(choice) = &self.choice else {
            return;
        };
        let row = match down {
            true => (choice.highlighted + 1).min(choice.statements.len() - 1),
            false => choice.highlighted.saturating_sub(1),
        };
        self.highlight_choice(row, cx);
    }

    /// Closes the list and puts the view back where it was scrolled.
    fn leave_choice(&mut self, cx: &mut Context<Self>) -> Option<Choice> {
        let choice = self.choice.as_ref()?;
        let scroll = choice.scroll;
        choice
            .view
            .update(cx, |view, cx| view.set_scroll_offset(scroll, cx));
        self.close_choice(cx)
    }

    /// Closes the list, if it is open.
    pub(super) fn close_choice(&mut self, cx: &mut Context<Self>) -> Option<Choice> {
        let choice = self.choice.take()?;
        choice.frame.dispose(cx);
        cx.notify();
        Some(choice)
    }

    /// The statements listed and the highlighted one.
    #[cfg(test)]
    pub fn choices(&self) -> Option<(Vec<&str>, usize)> {
        let choice = self.choice.as_ref()?;
        let listed = choice.statements.iter().map(|(_, sql)| sql.as_str());
        Some((listed.collect(), choice.highlighted))
    }

    /// Closes the list and does `then`, or else what it was opened for, with the statement
    /// at `row`, or else the highlighted one; `false` without a list to take from.
    pub(super) fn take_choice(
        &mut self,
        row: Option<usize>,
        then: Option<OnStatement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut choice) = self.leave_choice(cx) else {
            return false;
        };
        let row = row.unwrap_or(choice.highlighted);
        let (offset, sql) = choice.statements.swap_remove(row);
        then.unwrap_or(choice.then)(self, sql, offset, window, cx);
        true
    }
}
