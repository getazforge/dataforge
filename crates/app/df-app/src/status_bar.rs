use gpui_kit::component::input::EditorState;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::*;

/// The bar under the docks: the data source and the console's caret.
pub struct StatusLine {
    data_source: SharedString,
    editor: Entity<EditorState>,
    _observe_editor: Subscription,
}

impl StatusLine {
    pub fn new(data_source: String, editor: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let observe_editor = cx.observe(&editor, |_, _, cx| cx.notify());
        Self {
            data_source: data_source.into(),
            editor,
            _observe_editor: observe_editor,
        }
    }

    /// The caret as `line:column`, both counted from one.
    pub fn caret(&self, cx: &App) -> String {
        let position = self.editor.read(cx).cursor_position();
        format!("{}:{}", position.line + 1, position.character + 1)
    }
}

impl Render for StatusLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().id("status-bar").test_support().child(
            StatusBar::new()
                .left(self.data_source.clone())
                .right(self.caret(cx)),
        )
    }
}
