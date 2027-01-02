//! What the app's menus and searchable popups share: a row with its icon in a fixed
//! column, its title and, at the far side, its shortcut in muted text.

#[cfg(test)]
mod tests;

use df_core::commands::Command;
use df_core::keymap::Shortcut;
use gpui_kit::assets::IconName;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex};
use gpui_kit::*;

use crate::preferences;

/// The least width of a menu whose items have shortcuts.
pub const MENU_WIDTH: Pixels = px(220.);

const SEARCH_WIDTH: Pixels = px(640.);
const SEARCH_TOP: Pixels = px(96.);
/// A list row's text; the row's own padding brings it to the height of a menu's.
const ROW_HEIGHT: Pixels = px(15.);
const ICON: Pixels = px(14.);
const ICON_COLUMN: Pixels = px(16.);

/// The icon of a menu item or a submenu. A row without one keeps its place, so that the
/// titles of a menu line up.
pub fn menu_icon(icon: Option<IconName>) -> Icon {
    icon.map_or_else(Icon::empty, Icon::new)
        .with_size(ICON)
        .mr_1()
}

/// A menu's item; add what it does with `on_click`, and `disabled` or `checked`.
pub fn menu_item(
    id: &'static str,
    title: &'static str,
    icon: Option<IconName>,
    keys: Option<Shortcut>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        h_flex()
            .id(id)
            .test_support()
            .flex_1()
            .gap_6()
            .justify_between()
            .child(title)
            .children(keys.map(|keys| shortcut(keys, cx)))
    })
    .icon(menu_icon(icon))
    .accessibility_label(title)
}

/// The item of a registered command, with its icon and its shortcut.
pub fn command_item(command: &'static Command, cx: &App) -> PopupMenuItem {
    menu_item(
        command.id(),
        command.title(),
        command_icon(command),
        command.shortcut(preferences::keymap(cx)),
    )
}

/// An item led by something other than an icon, such as an engine's logo. All the items
/// of its menu are made here, for their titles to line up.
pub fn marked_item<E: IntoElement>(
    title: impl Into<SharedString>,
    mark: impl Fn(&App) -> E + 'static,
) -> PopupMenuItem {
    let title = title.into();
    let name = title.clone();
    PopupMenuItem::element(move |_, cx| {
        list_row(Some(mark(cx)))
            .h_auto()
            .child(div().flex_1().min_w_0().truncate().child(title.clone()))
    })
    .accessibility_label(name)
}

/// The content of a row of a searchable list, led by `mark` in the icons' column.
pub fn list_row(mark: Option<impl IntoElement>) -> Div {
    h_flex().flex_1().min_w_0().h(ROW_HEIGHT).gap_2().child(
        h_flex()
            .flex_none()
            .w(ICON_COLUMN)
            .justify_center()
            .children(mark),
    )
}

/// An icon at the size every popup draws it.
pub fn list_icon(icon: IconName) -> Icon {
    Icon::new(icon).with_size(ICON)
}

pub fn shortcut(keys: Shortcut, cx: &App) -> impl IntoElement + use<> {
    let keys = SharedString::from(keys.to_string());
    div()
        .id("chord")
        .aria_label(keys.clone())
        .test_support()
        .flex_none()
        .text_color(cx.theme().muted_foreground)
        .child(keys)
}

/// Opens `view`, a search field over its results, over the window and focuses it.
pub fn open_search<V: Render + Focusable>(
    view: &Entity<V>,
    window: &mut Window,
    cx: &mut App,
) -> DialogId {
    let content = view.clone();
    let dialog = window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(SEARCH_WIDTH)
            .margin_top(SEARCH_TOP)
            .p_0()
            .close_button(false)
            .child(content.clone())
    });
    view.focus_handle(cx).focus(window, cx);
    dialog
}

/// Runs `does` once the menu whose item was clicked has closed and given the focus back,
/// as happens after a dialog. The menu closes on an event queued after its click
/// handler, hence the two turns.
pub fn after_menu(
    window: &Window,
    cx: &mut App,
    does: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.defer(cx, move |window, cx| window.defer(cx, does));
}

/// The icon of a command where one is obvious.
pub fn command_icon(command: &Command) -> Option<IconName> {
    Some(match command.id() {
        "open_data" => IconName::Table2,
        "new" | "add_row" => IconName::Plus,
        "new_query" => IconName::SquareTerminal,
        "new_query_file" => IconName::FilePlus,
        "explorer" => IconName::FolderTree,
        "files" => IconName::Files,
        "output" => IconName::SquareTerminal,
        "sessions" => IconName::Plug,
        "new_table" => IconName::Grid2x2Plus,
        "edit_table" => IconName::Pencil,
        "copy_name" => IconName::Copy,
        "generate_ddl" => IconName::FileCode,
        "export" => IconName::Upload,
        "import" => IconName::Download,
        "dump" => IconName::HardDriveDownload,
        "restore" => IconName::HardDriveUpload,
        "copy_table" => IconName::Copy,
        "compare_data" => IconName::Columns2,
        "compare_structure" => IconName::ArrowLeftRight,
        "refresh" => IconName::RefreshCw,
        "rename" => IconName::TextCursorInput,
        "truncate" => IconName::Eraser,
        "drop" | "delete_rows" => IconName::Trash,
        "execute" => IconName::Play,
        "run_script" => IconName::FastForward,
        "explain" => IconName::ListTree,
        "explain_analyzed" => IconName::Hourglass,
        "quick_documentation" => IconName::BookOpenText,
        "find_usages" => IconName::SearchCode,
        "diagram" => IconName::Workflow,
        "full_text_search" => IconName::TextSearch,
        "toggle_bookmark" => IconName::Bookmark,
        "move_to_folder" => IconName::FolderInput,
        "go_to_definition" => IconName::FolderTree,
        "undo" => IconName::Undo,
        "redo" => IconName::Redo,
        "cut" => IconName::Scissors,
        "copy" => IconName::Copy,
        "paste" => IconName::Clipboard,
        "find" | "find_action" => IconName::Search,
        "find_object" => IconName::ScanSearch,
        "replace" => IconName::Replace,
        "reformat_code" => IconName::TextAlignStart,
        "duplicate_line" | "clone_row" => IconName::CopyPlus,
        "toggle_case" => IconName::CaseSensitive,
        "save_layout_changes" => IconName::Save,
        "layouts" => IconName::LayoutPanelLeft,
        "split_right" => IconName::Columns2,
        "split_down" => IconName::Rows2,
        "data_sources" => IconName::Database,
        "settings" => IconName::Settings,
        "close_project" => IconName::FolderX,
        "quit" => IconName::LogOut,
        "about" => IconName::Info,
        "revert_selected" => IconName::Undo2,
        "preview_changes" => IconName::Eye,
        "submit" => IconName::Check,
        "manage_columns" => IconName::Columns3,
        "order_by_column" => IconName::ArrowUpDown,
        "go_to_related" => IconName::Link2,
        "go_to_row" => IconName::Hash,
        "record_view" => IconName::LayoutList,
        "value_panel" => IconName::PanelRight,
        _ => return None,
    })
}
