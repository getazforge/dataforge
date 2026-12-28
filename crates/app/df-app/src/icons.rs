//! The app's icons: Lucide's, as gpui-kit bundles them, and a badge of our own for each
//! engine.

use std::borrow::Cow;

use df_driver_api::Engine;
use gpui_kit::assets::{Assets, IconName, icon_assets};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;

const BADGE: Pixels = px(16.);

// The ones gpui-kit's components do not use themselves, which its `Assets` leaves out.
icon_assets!(
    AppIcons,
    [
        Binary,
        Braces,
        CalendarClock,
        ChevronFirst,
        ChevronLast,
        ChevronsDownUp,
        Columns2,
        Columns3,
        CopyPlus,
        Database,
        Download,
        Eraser,
        FastForward,
        FileCode,
        FolderTree,
        FolderX,
        Funnel,
        Grid2x2Plus,
        Hash,
        KeyRound,
        Layers,
        LayoutPanelLeft,
        Link2,
        ListOrdered,
        ListRestart,
        ListTree,
        MessageSquareText,
        Pencil,
        Pin,
        PinOff,
        RotateCcw,
        Rows2,
        Save,
        ScanEye,
        ScanSearch,
        SquareFunction,
        Table2,
        TableProperties,
        Tag,
        TextAlignStart,
        TextCursorInput,
        ToggleLeft,
        Trash,
        Type,
        Upload
    ]
);

/// Every icon the window draws.
pub struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match AppIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        Ok(paths)
    }
}

/// A button that is only its icon, named by its tooltip.
pub fn icon_button(id: impl Into<ElementId>, icon: IconName, name: &'static str) -> Button {
    Button::new(id)
        .icon(icon)
        .tooltip(name)
        .accessibility_label(name)
        .ghost()
        .small()
}

/// Two letters on the engine's colour, for its data sources and consoles.
pub fn engine_badge(engine: Engine, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (letters, color) = match engine {
        Engine::Postgres => ("Pg", theme.info),
        Engine::MySql => ("My", theme.warning),
        Engine::MariaDb => ("Ma", theme.warning),
        Engine::Sqlite => ("Li", theme.primary),
        Engine::SqlServer => ("Ms", theme.danger),
        Engine::MongoDb => ("Mo", theme.success),
        Engine::Redis => ("Re", theme.danger),
    };
    badge(letters, color)
}

/// The initial of a project's name.
pub fn project_badge(name: &str, cx: &App) -> Div {
    let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    badge(initial, cx.theme().primary)
}

/// Letters on a small square of `color`.
pub fn badge(letters: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(BADGE)
        .rounded_sm()
        .bg(color.opacity(0.2))
        .text_color(color)
        .text_size(px(9.))
        .line_height(px(9.))
        .font_weight(FontWeight::BOLD)
        .child(letters.into())
}
