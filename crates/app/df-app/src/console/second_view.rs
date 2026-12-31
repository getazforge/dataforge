//! The tab of a console's second view. All but its editor is the console's.

use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelInfo, PanelState};
use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use super::{CloseRequested, ConsolePanel, Displayed};
use crate::editor_area::tab_list;

/// The name the view goes by in a captured layout.
pub const VIEW_NAME: &str = "ConsoleView";

pub struct SecondView {
    console: Entity<ConsolePanel>,
    editor: Entity<EditorState>,
    _console_changes: Subscription,
}

impl SecondView {
    pub(super) fn new(
        console: Entity<ConsolePanel>,
        editor: Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _console_changes: cx.observe(&console, |_, _, cx| cx.notify()),
            console,
            editor,
        }
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }
}

impl EventEmitter<PanelEvent> for SecondView {}

impl EventEmitter<CloseRequested> for SecondView {}

impl EventEmitter<Displayed> for SecondView {}

impl Focusable for SecondView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl BasePanel for SecondView {
    fn panel_name(&self) -> &'static str {
        VIEW_NAME
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.console.update(cx, |console, cx| {
            if let Some(split) = &mut console.split {
                split.shown = active;
            }
            cx.notify();
        });
        if active {
            cx.emit(Displayed);
        }
    }

    fn dump(&self, cx: &App) -> PanelState {
        let mut state = PanelState::new(VIEW_NAME);
        state.info = PanelInfo::panel(self.console.read(cx).number.into());
        state
    }
}

impl Panel for SecondView {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let console = self.console.read(cx);
        let shown = console.split.as_ref().is_some_and(|split| split.shown);
        let close_id = ("close-view", console.number).into();
        let title = console.tab_title(shown, cx);
        title.render(close_id, |cx| cx.emit(CloseRequested), cx)
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}

impl Render for SecondView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.console
            .update(cx, |console, cx| console.pane(&self.editor, cx))
    }
}
