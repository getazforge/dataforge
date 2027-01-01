//! Two views of one console, for two panes. The editor component keeps its text with its
//! caret and scroll, so each view has an editor of its own, which takes every change made
//! in the other. The undo history is the first one's, whichever view the user is in.

use std::ops::Range;

use gpui_kit::component::input::{Editor, EditorState, InputEvent, Redo, RopeExt, Undo};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use lsp_types::TextEdit;

use super::second_view::SecondView;
use super::{ConsolePanel, context_menu, line_edits, options, source, statement_marks};
use crate::query_history;

/// As the editor gives them: the active one first, each with whether it is reversed.
type Selections = Vec<(Range<usize>, bool)>;

/// What a console shown in two panes has besides its first editor.
pub(super) struct Split {
    second: Entity<EditorState>,
    /// The second view's tab is the one its group shows.
    pub(super) shown: bool,
    /// The first editor's selections while the user edits in the second. Put back only
    /// when the user returns: moving its caret would end the undo step that typing
    /// builds up.
    held: Option<Selections>,
    _subscriptions: [Subscription; 4],
}

pub(super) fn new_editor(
    text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    let view = cx.new(|cx| {
        EditorState::new(window, cx)
            .language("sql")
            // The console has its own Find bar.
            .searchable(false)
            .default_value(text)
    });
    options::apply(&view, window, cx);
    view
}

impl ConsolePanel {
    pub(super) fn views(&self) -> impl Iterator<Item = &Entity<EditorState>> {
        let second = self.split.as_ref().map(|split| &split.second);
        std::iter::once(&self.first).chain(second)
    }

    pub fn first_editor(&self) -> &Entity<EditorState> {
        &self.first
    }

    /// Whether the tab of either view is on screen.
    pub(super) fn is_shown(&self) -> bool {
        self.shown || self.split.as_ref().is_some_and(|split| split.shown)
    }

    /// Opens a second view, where the user goes on, as the first one is.
    pub fn split(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<SecondView> {
        let first = self.first.read(cx);
        let (text, selections, scroll) = (first.value(), first.selections(), first.scroll_offset());
        let second = new_editor(text, window, cx);
        second.update(cx, |second, cx| {
            second.set_selections(selections, cx);
            second.set_scroll_offset(scroll, cx);
        });
        source::set_language(
            &second,
            &self.backend,
            self.number,
            self.engine(),
            &self.explorer,
            cx,
        );
        self.statement_marks.add_view(&second, cx);
        self.add_current_statement(&second, cx);
        let subscriptions = [
            self.follow_view(&self.first.clone(), window, cx),
            self.follow_view(&second, window, cx),
            Self::follow_focus(&self.first.clone(), window, cx),
            Self::follow_focus(&second, window, cx),
        ];
        self.split = Some(Split {
            second: second.clone(),
            shown: false,
            held: None,
            _subscriptions: subscriptions,
        });
        self.mark_active_line(true, window, cx);
        self.watch_tables(cx);
        self.look_at(&second, cx);
        let console = cx.entity();
        cx.new(|cx| SecondView::new(console, second, cx))
    }

    /// Goes back to one view, as the one that is not `closed` was left.
    pub fn join(
        &mut self,
        closed: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.look_at(&self.first.clone(), cx);
        let Some(Split { second, .. }) = self.split.take() else {
            return;
        };
        if *closed == self.first {
            let left = second.read(cx);
            let (selections, scroll) = (left.selections(), left.scroll_offset());
            self.first.update(cx, |first, cx| {
                first.set_selections(selections, cx);
                first.set_scroll_offset(scroll, cx);
            });
        }
        self.find.take_if(|bar| bar.is_on(&second));
        self.statement_marks.drop_view();
        self.current_statements.pop();
        self.mark_active_line(false, window, cx);
        self.watch_tables(cx);
    }

    /// With two views, only the one the user is in marks the line of its caret.
    fn mark_active_line(&self, only_focused: bool, window: &mut Window, cx: &mut App) {
        for view in self.views() {
            view.update(cx, |view, cx| {
                view.set_active_line_only_when_focused(only_focused, window, cx);
            });
        }
    }

    fn follow_view(
        &self,
        view: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            view,
            window,
            |this, view, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.mirror(view, window, cx);
                }
            },
        )
    }

    fn follow_focus(
        view: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let handle = view.focus_handle(cx);
        let view = view.clone();
        cx.on_focus_in(&handle, window, move |this, _, cx| this.look_at(&view, cx))
    }

    /// Makes `view` the one the console's commands act on.
    pub fn look_at(&mut self, view: &Entity<EditorState>, cx: &mut Context<Self>) {
        if self.editor == *view {
            return;
        }
        self.editor = view.clone();
        let held = self.split.as_mut().and_then(|split| split.held.take());
        if let Some(selections) = held {
            self.first.update(cx, |first, cx| {
                let scroll = first.scroll_offset();
                first.set_selections(selections, cx);
                first.set_scroll_offset(scroll, cx);
            });
        }
        cx.notify();
    }

    /// Brings the other view to the text of `from`. A view that took a change reports it
    /// as its own, and finds the two alike.
    fn mirror(&mut self, from: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(to) = self.views().find(|view| *view != from).cloned() else {
            return;
        };
        let after = from.read(cx).text().clone();
        if *to.read(cx).text() == after {
            return;
        }
        let after = after.to_string();
        self.keep_place(&to, cx, |cx| {
            to.update(cx, |to, cx| {
                let before = to.value();
                let (old, new) = line_edits::difference(&before, &after);
                let at = |offset| to.text().offset_to_position(offset);
                let range = lsp_types::Range::new(at(old.start), at(old.end));
                let edit = TextEdit::new(range, after[new].to_owned());
                // Unlike typed text, this neither closes brackets nor suggests names.
                to.apply_lsp_edits(&vec![edit], window, cx);
            });
        });
    }

    /// Does `change` to the text of `view`, whose selections stay on what they were and
    /// whose scroll stays. Answers where the text is new.
    fn keep_place(
        &mut self,
        view: &Entity<EditorState>,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut App),
    ) -> Option<Range<usize>> {
        let place = |view: &EditorState| (view.value(), view.selections(), view.scroll_offset());
        let (before, selections, scroll) = place(view.read(cx));
        let away = *view == self.first && self.editor != self.first;
        let split = self.split.as_mut()?;
        let selections = split.held.take().unwrap_or(selections);
        change(cx);
        let after = view.read(cx).value();
        let (old, new) = line_edits::difference(&before, &after);
        let moved = |at: usize| match at {
            at if at <= old.start => at,
            at if at >= old.end => at - old.end + new.end,
            // Clipped to a character when it is set.
            at => at.min(new.end),
        };
        let selections = selections
            .into_iter()
            .map(|(range, reversed)| (moved(range.start)..moved(range.end), reversed))
            .collect();
        view.update(cx, |view, cx| {
            if away {
                split.held = Some(selections);
            } else {
                view.set_selections(selections, cx);
            }
            view.set_scroll_offset(scroll, cx);
        });
        (before != after).then_some(new)
    }

    /// Undoes or redoes from the second view: the first editor does it, and the caret
    /// goes where the text changed.
    fn replay(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.first.clone();
        let changed = self.keep_place(&first, cx, |cx| {
            first.focus_handle(cx).dispatch_action(action, window, cx);
        });
        cx.stop_propagation();
        let Some(changed) = changed else {
            return;
        };
        self.mirror(&first, window, cx);
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(changed.end..changed.end, cx);
        });
    }

    /// What the pane with `view` shows.
    pub(super) fn pane(
        &self,
        view: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let is_second = *view != self.first;
        let mut editor = div()
            .id("editor")
            .test_support()
            .relative()
            .flex_1()
            .min_h_0();
        if is_second {
            editor = editor
                .capture_action(
                    cx.listener(|this, undo: &Undo, window, cx| this.replay(undo, window, cx)),
                )
                .capture_action(
                    cx.listener(|this, redo: &Redo, window, cx| this.replay(redo, window, cx)),
                );
        }
        let editor = editor
            .child(
                Editor::new(view)
                    // Its own menu moves the caret and then shows nothing: ours follows.
                    .context_menu(|_, _, _| NativeMenu::new())
                    .bordered(false)
                    .size_full(),
            )
            .child(statement_marks::time_labels(cx.entity(), view.clone()))
            .context_menu(move |menu, _, cx| context_menu::build(menu, &this, cx));
        // The first editor undoes only while it is in the window, and its tab may be behind
        // another one.
        let undoes = (is_second && !self.shown).then(|| {
            div()
                .absolute()
                .w_full()
                .h_0()
                .overflow_hidden()
                .child(Editor::new(&self.first).bordered(false).size_full())
        });
        let bar = self.find.as_ref().filter(|bar| bar.is_on(view));
        let view = view.clone();
        let console = self.with_choice(self.on_commands(v_flex(), cx), &view, cx);
        console
            .relative()
            .size_full()
            .key_context(query_history::CONTEXT)
            // Before the button or the editor under the pointer hears of it.
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| this.look_at(&view, cx)))
            .on_action(cx.listener(Self::show_history))
            .on_action(cx.listener(Self::reformat))
            .on_action(cx.listener(Self::toggle_line_comment))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::join_lines))
            .on_action(cx.listener(Self::toggle_case))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::close_find))
            .children(undoes)
            .child(self.toolbar(cx))
            .children(bar.map(|bar| bar.render(cx)))
            .child(editor)
    }
}
