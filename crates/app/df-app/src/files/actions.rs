//! What a file's menu and the keys do with it.

use df_core::workspace::{QueryFile, QueryFileError};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::{CONTEXT, FilesPanel};
use crate::dialog::{DialogBody, open_dialog};
use crate::editor_area::EditorArea;
use crate::layouts::prompt::{PromptView, Submitted};
use crate::notifications::{Level, Notice, notify};
use crate::popup::{self, menu_item};

actions!(files, [OpenFile, RenameFile, DeleteFile]);

/// Every files panel asks for the bindings, and the first one makes them.
pub(super) fn bind_keys(cx: &mut App) {
    let bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&OpenFile)
        .next()
        .is_some();
    if !bound {
        cx.bind_keys([
            KeyBinding::new("enter", OpenFile, Some(CONTEXT)),
            KeyBinding::new("f2", RenameFile, Some(CONTEXT)),
            KeyBinding::new("delete", DeleteFile, Some(CONTEXT)),
        ]);
    }
}

type Does = fn(&mut FilesPanel, &QueryFile, &mut Window, &mut Context<FilesPanel>);

/// Fills `menu` with what can be done with `file`.
pub(super) fn menu(menu: PopupMenu, file: &QueryFile, panel: &WeakEntity<FilesPanel>) -> PopupMenu {
    let item = |id, title, icon, does: Does| {
        let (file, panel) = (file.clone(), panel.clone());
        menu_item(id, title, icon, None).on_click(move |_, window, cx| {
            let (file, panel) = (file.clone(), panel.clone());
            // After the menu has closed and given the focus back.
            window.defer(cx, move |window, cx| {
                // The panel is gone only while the window closes.
                let _ = panel.update(cx, |panel, cx| does(panel, &file, window, cx));
            });
        })
    };
    let items: [PopupMenuItem; 3] = [
        item(
            "file-open",
            "Open",
            Some(IconName::FileCode),
            FilesPanel::open,
        ),
        item(
            "file-rename",
            "Rename",
            Some(IconName::TextCursorInput),
            FilesPanel::rename,
        ),
        item(
            "file-delete",
            "Delete",
            Some(IconName::Trash),
            FilesPanel::delete,
        ),
    ];
    let menu = menu.min_w(popup::MENU_WIDTH);
    items
        .into_iter()
        .fold(menu, PopupMenu::item)
        .separator()
        .item(item(
            "file-copy-path",
            "Copy path",
            Some(IconName::Copy),
            FilesPanel::copy_path,
        ))
        .item(item(
            "file-reveal",
            "Show in file manager",
            Some(IconName::FolderOpen),
            FilesPanel::reveal,
        ))
}

impl FilesPanel {
    fn selected_file(&self, cx: &App) -> Option<QueryFile> {
        self.file(&self.selected_id(cx)?).cloned()
    }

    /// Opens the selected file, or opens and closes the selected folder.
    pub(super) fn open_selected(
        &mut self,
        _: &OpenFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(file) = self.selected_file(cx) {
            return self.open(&file, window, cx);
        }
        let Some(id) = self.selected_id(cx) else {
            return;
        };
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id.clone());
        }
        self.rebuild(Some(id), cx);
    }

    pub(super) fn rename_selected(
        &mut self,
        _: &RenameFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(file) = self.selected_file(cx) {
            self.rename(&file, window, cx);
        }
    }

    pub(super) fn delete_selected(
        &mut self,
        _: &DeleteFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(file) = self.selected_file(cx) {
            self.delete(&file, window, cx);
        }
    }

    pub(super) fn open(&mut self, file: &QueryFile, window: &mut Window, cx: &mut Context<Self>) {
        // The editor area is gone only while the window closes.
        let _ = self
            .editors
            .update(cx, |editors, cx| editors.open_file(file, window, cx));
    }

    fn rename(&mut self, file: &QueryFile, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| PromptView::name(file.name(), "Rename", window, cx));
        let file = file.clone();
        self.ask("Rename file", view, window, cx, move |editors, name, cx| {
            editors.rename_file(&file, name, cx)
        });
    }

    fn delete(&mut self, file: &QueryFile, window: &mut Window, cx: &mut Context<Self>) {
        let question = format!("Delete `{}`?", file.name());
        let view = cx.new(|_| PromptView::confirm(question, "Delete"));
        let file = file.clone();
        self.ask("Delete file", view, window, cx, move |editors, _, cx| {
            editors.delete_file(&file, cx)
        });
    }

    /// Opens a dialog that does `change` with what is typed, and stays to show why not.
    fn ask(
        &mut self,
        title: &'static str,
        view: Entity<PromptView>,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut EditorArea, &str, &mut Context<EditorArea>) -> Result<(), QueryFileError>
        + 'static,
    ) {
        let dialog = open_dialog(title.into(), &view, window, cx);
        self.prompt = Some(cx.subscribe_in(
            &view,
            window,
            move |this, view, Submitted(typed): &Submitted, window, cx| {
                let changed = this
                    .editors
                    .update(cx, |editors, cx| change(editors, typed, cx));
                match changed {
                    Ok(Err(error)) => {
                        view.update(cx, |view, cx| view.failed(error.to_string(), cx))
                    }
                    // Done, or the editor area is gone with the window.
                    _ => window.close_dialog_by_id(dialog, cx),
                }
            },
        ));
    }

    fn copy_path(&mut self, file: &QueryFile, _: &mut Window, cx: &mut Context<Self>) {
        self.with_path(file, cx, |path, cx| {
            let text = path.display().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        });
    }

    fn reveal(&mut self, file: &QueryFile, _: &mut Window, cx: &mut Context<Self>) {
        self.with_path(file, cx, |path, cx| cx.reveal_path(path));
    }

    fn with_path(
        &self,
        file: &QueryFile,
        cx: &mut Context<Self>,
        does: impl FnOnce(&std::path::Path, &mut App),
    ) {
        match self.store.path(file) {
            Ok(path) => does(&path, cx),
            Err(error) => notify(
                Notice::new(Level::Error, "File not found").detail(error.to_string()),
                cx,
            ),
        }
    }
}
