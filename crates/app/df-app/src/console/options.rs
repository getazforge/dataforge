//! What the editor settings ask of each view of a console, now and after each change.

use std::ops::Range;

use df_core::query::{self, AtCaret};
use df_driver_api::Engine;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    EditorState, RangeDecoration, RangeDecorationCollection, Rope, TabSize,
};
use gpui_kit::*;

use super::ConsolePanel;
use crate::preferences::{self, Preferences};

/// Gives the editor of a view the settings it draws and types with.
pub(super) fn apply(view: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
    let settings = preferences::get(cx);
    let (soft_wrap, line_numbers) = (settings.soft_wrap, settings.line_numbers);
    let close_pairs = settings.close_pairs;
    let tab = TabSize {
        tab_size: settings.indent_size as usize,
        hard_tabs: settings.indent_with_tabs,
    };
    view.update(cx, |view, cx| {
        view.set_soft_wrap(soft_wrap, window, cx);
        view.set_line_number(line_numbers, window, cx);
        view.set_auto_close(close_pairs, window, cx);
        view.set_tab_size(tab, cx);
    });
}

/// The frame around the statement of the caret's line in one view: what Execute runs.
pub(super) struct CurrentStatement {
    view: Entity<EditorState>,
    frame: RangeDecorationCollection,
    /// What the frame was last drawn for; `None` while there is none to draw.
    seen: Option<(Engine, Range<usize>, Rope)>,
    _follow_caret: Subscription,
}

impl CurrentStatement {
    fn update(&mut self, engine: Engine, cx: &mut App) {
        let on = preferences::get(cx).highlight_statement;
        let view = self.view.read(cx);
        let seen = on.then(|| (engine, view.selected_range(), view.text().clone()));
        // Drawing notifies the view, which asks again.
        if seen == self.seen {
            return;
        }
        let statement = seen.as_ref().and_then(|(engine, selection, text)| {
            // A selection is run as it is, and shows itself.
            if !selection.is_empty() {
                return None;
            }
            match query::at_caret(*engine, &text.to_string(), selection.start) {
                AtCaret::On(statement) => Some(statement.span),
                AtCaret::Between(_) => None,
            }
        });
        let color = cx.theme().muted_foreground.opacity(0.5);
        let frame = statement.map(|range| RangeDecoration::new(range).with_color(color));
        self.seen = seen;
        self.frame.set(frame.into_iter().collect(), cx);
    }
}

impl ConsolePanel {
    /// The frames drawn around the current statement, view by view.
    #[cfg(test)]
    pub fn current_statement_frames(&self, cx: &App) -> Vec<Vec<Range<usize>>> {
        let frames = self.current_statements.iter();
        frames.map(|current| current.frame.get_ranges(cx)).collect()
    }

    /// Has `view` follow the caret with the frame of its statement.
    pub(super) fn add_current_statement(
        &mut self,
        view: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        let frame = view.update(cx, |view, cx| {
            view.create_range_decorations_collection(Vec::new(), cx)
        });
        self.current_statements.push(CurrentStatement {
            view: view.clone(),
            frame,
            seen: None,
            _follow_caret: cx.observe(view, |this, _, cx| this.mark_current_statements(cx)),
        });
        self.mark_current_statements(cx);
    }

    pub(super) fn mark_current_statements(&mut self, cx: &mut App) {
        let engine = self.engine();
        for current in &mut self.current_statements {
            current.update(engine, cx);
        }
    }

    /// Takes each change of the settings to the views there are.
    pub(super) fn follow_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_global_in::<Preferences>(window, |this, window, cx| {
            for view in this.views() {
                apply(view, window, cx);
            }
            this.statement_marks.draw(&this.first, cx);
            this.mark_current_statements(cx);
            cx.notify();
        })
        .detach();
    }
}
