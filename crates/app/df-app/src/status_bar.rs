use df_core::TxState;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::*;

use gpui_kit::assets::IconName;

use crate::backend::Backend;
use crate::console::tx_badge;
use crate::editor_area::EditorArea;
use crate::engine_icon::engine_icon;
use crate::explorer::{Connection, ExplorerPanel};

/// The bar under the docks: where the active console is, and its transaction, caret and
/// text format, then whether the data source is connected.
pub struct StatusLine {
    backend: Backend,
    explorer: Entity<ExplorerPanel>,
    editors: Entity<EditorArea>,
    _observe: [Subscription; 2],
}

impl StatusLine {
    pub fn new(
        backend: Backend,
        explorer: Entity<ExplorerPanel>,
        editors: Entity<EditorArea>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = [
            cx.observe(&editors, |_, _, cx| cx.notify()),
            cx.observe(&explorer, |_, _, cx| cx.notify()),
        ];
        Self {
            backend,
            explorer,
            editors,
            _observe: observe,
        }
    }

    /// `None` without a data source.
    pub fn data_source(&self) -> Option<SharedString> {
        let source = self.backend.source().ok()?;
        Some(source.name.clone().into())
    }

    /// The database the sessions open on, when the data source names one.
    fn database(&self) -> Option<SharedString> {
        let database = &self.backend.source().ok()?.database;
        (!database.is_empty()).then(|| database.clone().into())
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

    /// How the active console's first line ends; `LF` while there is only one.
    pub fn line_separator(&self, cx: &App) -> Option<&'static str> {
        let console = self.editors.read(cx).active_console()?;
        let text = console.read(cx).editor().read(cx).text();
        let mut previous = '\n';
        for next in text.chars() {
            if next == '\n' {
                return Some(if previous == '\r' { "CRLF" } else { "LF" });
            }
            previous = next;
        }
        Some("LF")
    }

    fn breadcrumb(&self, cx: &App) -> impl IntoElement + use<> {
        let places = [self.data_source(), self.database(), self.console(cx)];
        let mut trail = h_flex().gap_1();
        if let Ok(source) = self.backend.source() {
            trail = trail.child(engine_icon(source.engine, cx));
        }
        for (position, place) in places.into_iter().flatten().enumerate() {
            if position > 0 {
                trail = trail.child(Icon::new(IconName::ChevronRight).xsmall());
            }
            trail = trail.child(place);
        }
        trail
    }

    fn connection(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let theme = cx.theme();
        let (text, color) = match self.explorer.read(cx).connection() {
            Connection::None => return None,
            Connection::Opening => ("Connecting", theme.warning),
            Connection::Open => ("Connected", theme.success),
            Connection::Failed => ("Not connected", theme.danger),
        };
        let state = h_flex()
            .id("connection")
            .test_support()
            .role(Role::Label)
            .aria_label(text)
            .gap_1p5()
            .child(div().size_1p5().rounded_full().bg(color))
            .child(text);
        Some(state)
    }
}

impl Render for StatusLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let separator = self.line_separator(cx);
        let state = h_flex()
            .gap_4()
            .children(tx_badge(self.tx_state(cx)))
            .children(self.caret(cx))
            .children(separator)
            // The only one an editor holds.
            .children(separator.map(|_| "UTF-8"))
            .children(self.connection(cx));
        let bar = StatusBar::new()
            .px_3()
            .left(self.breadcrumb(cx))
            .right(state);
        div().id("status-bar").test_support().child(bar)
    }
}
