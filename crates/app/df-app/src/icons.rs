//! The app's icons: Lucide's, as gpui-kit bundles them, and the engines' logos.

use std::borrow::Cow;

use df_core::keymap::Action;
use gpui_kit::assets::{Assets, IconName, icon_assets};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;

use crate::engine_icon::LOGOS;
use crate::preferences;

const BADGE: Pixels = px(16.);

// The ones gpui-kit's components do not use themselves, which its `Assets` leaves out.
icon_assets!(
    AppIcons,
    [
        ArrowLeftRight,
        ArrowUpDown,
        Binary,
        Bookmark,
        BookOpenText,
        Braces,
        CalendarClock,
        ChevronFirst,
        ChevronLast,
        ChevronsDownUp,
        ChevronsUpDown,
        Clipboard,
        Columns2,
        Columns3,
        CopyPlus,
        Database,
        Download,
        Eraser,
        FastForward,
        FileCode,
        FilePlus,
        Files,
        FolderInput,
        FolderPlus,
        FolderTree,
        FolderX,
        Fullscreen,
        Funnel,
        Grid2x2Plus,
        HardDriveDownload,
        HardDriveUpload,
        Hash,
        Hourglass,
        KeyRound,
        Layers,
        LayoutDashboard,
        LayoutList,
        LayoutPanelLeft,
        Link2,
        ListOrdered,
        ListRestart,
        ListTree,
        LocateFixed,
        LockOpen,
        LogOut,
        MessageSquareText,
        Palette,
        Pencil,
        Pin,
        PinOff,
        Plug,
        Redo,
        RotateCcw,
        Rows2,
        Save,
        ScanEye,
        ScanSearch,
        Scissors,
        SearchCode,
        SlidersHorizontal,
        SquareCheck,
        SquareFunction,
        StickyNote,
        Table2,
        TableProperties,
        Tag,
        TextAlignStart,
        TextCursorInput,
        TextSearch,
        TextWrap,
        ToggleLeft,
        Trash,
        Type,
        Undo,
        Unplug,
        Upload,
        User,
        Users,
        Workflow,
        Zap,
        ZoomIn,
        ZoomOut
    ]
);

/// Every icon the window draws.
pub struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, logo)) = LOGOS.iter().find(|(logo, _)| *logo == path) {
            return Ok(Some(Cow::Borrowed(logo)));
        }
        match AppIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        let logos = LOGOS.iter().map(|(logo, _)| *logo);
        paths.extend(logos.filter(|logo| logo.starts_with(path)).map(Into::into));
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

/// [`icon_button`] for what `action` does too, with its shortcut in the tooltip.
pub fn action_button(
    id: impl Into<ElementId>,
    icon: IconName,
    name: &'static str,
    action: Action,
    cx: &App,
) -> Button {
    let button = icon_button(id, icon, name);
    match preferences::keymap(cx).shortcut(action) {
        Some(keys) => button.tooltip(format!("{name} ({keys})")),
        None => button,
    }
}

/// The initial of a project's name, on a small square.
pub fn project_badge(name: &str, cx: &App) -> Div {
    let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    let color = cx.theme().primary;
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
        .child(initial)
}
