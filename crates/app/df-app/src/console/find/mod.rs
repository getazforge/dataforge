//! Find and Replace in the console's editor. The matches are the core's, and the bar
//! above the editor steps through them. The editor's own search stays off, because it
//! matches in its own way.

mod view;

use df_core::editor::{Buffer, Matches};
use df_core::keymap::Action;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    EditorState, Escape, InputEvent, InputState, RangeDecoration, RangeDecorationCollection,
    RangeDecorationStyle,
};
use gpui_kit::*;

use super::ConsolePanel;
use crate::query_history::CONTEXT as CONSOLE;
use crate::shortcuts;

actions!(console, [Find, Replace]);

/// The key context of the bar, whose buttons close it on Escape as its fields do.
const CONTEXT: &str = "FindBar";

/// Every console asks for the bindings, and the first one makes them.
pub(super) fn bind_keys(cx: &mut App) {
    shortcuts::bind(Action::Replace, Replace, CONSOLE, cx);
    if shortcuts::bind(Action::Find, Find, CONSOLE, cx) {
        cx.bind_keys([KeyBinding::new("escape", Escape, Some(CONTEXT))]);
    }
}

/// The open bar.
pub(super) struct FindBar {
    /// The view it is over, and searches.
    editor: Entity<EditorState>,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    /// Whether the replacement field shows.
    replacing: bool,
    /// As of the last change to the query or the text.
    matches: Matches,
    highlights: RangeDecorationCollection,
    _subscriptions: [Subscription; 3],
}

impl FindBar {
    pub(super) fn is_on(&self, view: &Entity<EditorState>) -> bool {
        self.editor == *view
    }
}

impl ConsolePanel {
    pub fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(false, window, cx);
    }

    pub fn replace(&mut self, _: &Replace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(true, window, cx);
    }

    /// Opens the bar, or turns the open one into this kind, and focuses the query.
    fn open_find(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        // What is selected in the editor becomes the query; the field holds one line.
        let editor = self.editor.read(cx);
        let selected = (editor.focus_handle(cx).is_focused(window)
            && !editor.selected_range().is_empty())
        .then(|| editor.selected_value())
        .filter(|selected| !selected.contains('\n'));

        let mut bar = match self.find.take() {
            Some(bar) if bar.is_on(&self.editor) => bar,
            other => {
                if let Some(bar) = other {
                    bar.highlights.dispose(cx);
                }
                self.new_find_bar(window, cx)
            }
        };
        bar.replacing = replacing;
        bar.query.update(cx, |query, cx| {
            if let Some(selected) = selected {
                query.set_value(selected, window, cx);
            }
            query.focus(window, cx);
            query.select_all(window, cx);
        });
        self.find = Some(bar);
        self.show_current_match(cx);
    }

    fn new_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace"));
        let highlights = self.editor.update(cx, |editor, cx| {
            editor.create_range_decorations_collection(Vec::new(), cx)
        });
        let subscriptions = [
            cx.subscribe(&query, |this, _, event, cx| match event {
                InputEvent::Change => this.show_current_match(cx),
                InputEvent::PressEnter {
                    secondary: false,
                    shift,
                } => this.step_match(!shift, cx),
                _ => {}
            }),
            cx.subscribe_in(&replacement, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter {
                    secondary: false, ..
                } = event
                {
                    this.replace_current(window, cx);
                }
            }),
            // An edit moves the matches, but not the user.
            cx.subscribe(&self.editor, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh_matches(cx);
                }
            }),
        ];
        FindBar {
            editor: self.editor.clone(),
            query,
            replacement,
            replacing: false,
            matches: Matches::default(),
            highlights,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn close_find(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.find.take_if(|bar| bar.is_on(&self.editor)) else {
            cx.propagate();
            return;
        };
        bar.highlights.dispose(cx);
        self.editor.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Finds the query again, from the selection on, and highlights what it matches.
    fn refresh_matches(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else {
            return;
        };
        let editor = bar.editor.read(cx);
        let mut buffer = Buffer::new(editor.value().to_string());
        // The editor's selection is always a range of its own text.
        let _ = buffer.select(editor.selected_range());
        bar.matches = buffer.find(&bar.query.read(cx).value());
        let color = cx.theme().warning;
        let highlights = bar.matches.ranges.iter().enumerate().map(|(at, range)| {
            let current = bar.matches.current == Some(at);
            RangeDecoration::new(range.clone())
                .with_style(RangeDecorationStyle::Fill)
                .with_color(color.opacity(if current { 0.6 } else { 0.25 }))
        });
        bar.highlights.set(highlights.collect(), cx);
        cx.notify();
    }

    /// Selects the first match from the selection on, which scrolls to it.
    fn show_current_match(&mut self, cx: &mut Context<Self>) {
        self.refresh_matches(cx);
        if let Some(range) = self.current_match() {
            self.select_match(range, cx);
        }
    }

    /// Goes to the match after the selected one, or before it, wrapping around.
    fn step_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        // The user may have moved since the last search.
        self.refresh_matches(cx);
        let Some(bar) = &self.find else {
            return;
        };
        let Some(current) = bar.matches.current else {
            return;
        };
        let count = bar.matches.ranges.len();
        // Away from every match, the one from the caret on is the next one.
        let on_it = self.editor.read(cx).selected_range() == bar.matches.ranges[current];
        let next = match (forward, on_it) {
            (true, true) => current + 1,
            (true, false) => current,
            (false, _) => current + count - 1,
        };
        let range = bar.matches.ranges[next % count].clone();
        self.select_match(range, cx);
    }

    fn select_match(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_selected_range(range, cx));
        self.refresh_matches(cx);
    }

    fn current_match(&self) -> Option<std::ops::Range<usize>> {
        let matches = &self.find.as_ref()?.matches;
        matches.current.map(|at| matches.ranges[at].clone())
    }

    /// Replaces the current match and goes to the one after the replacement.
    fn replace_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_matches(cx);
        let (Some(range), Some(bar)) = (self.current_match(), &self.find) else {
            return;
        };
        let replacement = bar.replacement.read(cx).value();
        // Selected first, so that one undo brings the match back selected.
        self.select_match(range.clone(), cx);
        self.edit_buffer(|buffer| buffer.type_text(&replacement), window, cx);
        // Past the replacement, which may match the query itself.
        let end = range.start + replacement.len();
        self.editor
            .update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
        self.show_current_match(cx);
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = &self.find else {
            return;
        };
        let query = bar.query.read(cx).value();
        let replacement = bar.replacement.read(cx).value();
        self.edit_buffer(
            |buffer| {
                buffer.replace_all(&query, &replacement);
            },
            window,
            cx,
        );
        self.refresh_matches(cx);
    }
}
