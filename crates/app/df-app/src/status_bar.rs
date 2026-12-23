use df_core::TxState;
use gpui_kit::component::h_flex;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::*;

use crate::console::tx_badge;
use crate::editor_area::EditorArea;

/// The bar under the docks: the data source, and the active console with its
/// transaction and caret.
pub struct StatusLine {
    data_source: SharedString,
    editors: Entity<EditorArea>,
    _observe_editors: Subscription,
}

impl StatusLine {
    pub fn new(data_source: String, editors: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        let observe_editors = cx.observe(&editors, |_, _, cx| cx.notify());
        Self {
            data_source: data_source.into(),
            editors,
            _observe_editors: observe_editors,
        }
    }

    /// The active console's name, when one is open.
    pub fn console(&self, cx: &App) -> Option<SharedString> {
        let console = self.editors.read(cx).active_console()?;
        Some(console.read(cx).name())
    }

    /// The active console's transaction, idle without a console.
    pub fn tx_state(&self, cx: &App) -> TxState {
        let console = self.editors.read(cx).active_console();
        console.map_or(TxState::Idle, |console| console.read(cx).tx_state())
    }

    /// The active console's caret as `line:column`, both counted from one.
    pub fn caret(&self, cx: &App) -> Option<String> {
        let console = self.editors.read(cx).active_console()?;
        let position = console.read(cx).editor().read(cx).cursor_position();
        Some(format!("{}:{}", position.line + 1, position.character + 1))
    }
}

impl Render for StatusLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let position = h_flex()
            .gap_3()
            .children(tx_badge(self.tx_state(cx)))
            .children(self.console(cx))
            .children(self.caret(cx));
        div().id("status-bar").test_support().child(
            StatusBar::new()
                .left(self.data_source.clone())
                .right(position),
        )
    }
}
