//! How far a data source has got, and how the app shows it.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    /// Not asked for, or ended by the user.
    #[default]
    Closed,
    Opening,
    Open,
    /// It could not be opened, or was lost.
    Failed,
}

impl Connection {
    pub fn name(self) -> &'static str {
        match self {
            Self::Closed => "Not connected",
            Self::Opening => "Connecting",
            Self::Open => "Connected",
            Self::Failed => "Connection failed",
        }
    }

    pub fn dot(self, cx: &App) -> Div {
        let theme = cx.theme();
        let color = match self {
            Self::Closed => theme.muted_foreground,
            Self::Opening => theme.warning,
            Self::Open => theme.success,
            Self::Failed => theme.danger,
        };
        div().flex_none().size_1p5().rounded_full().bg(color)
    }
}
