//! The folders of the disk attached to the project: each is a root of its own after the
//! query files, read one level at a time as it is opened.

use std::path::{Path, PathBuf};

use df_core::workspace::{QueryFile, WorkspaceStore, read_folder};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

use super::{FilesPanel, actions};
use crate::notifications::{Level, Notice, notify};
use crate::{popup, project_store};

const FOLDER_ID: &str = "disk-folder:";
const FILE_ID: &str = "disk-file:";
const NOT_ATTACHED: &str = "Folder not attached";

fn folder_id(folder: &Path) -> SharedString {
    format!("{FOLDER_ID}{}", folder.display()).into()
}

/// The folder of the disk the row `id` is for, if it is for one.
pub(super) fn folder_of(id: &str) -> Option<PathBuf> {
    id.strip_prefix(FOLDER_ID).map(PathBuf::from)
}

pub(super) fn file_id(path: &Path) -> SharedString {
    format!("{FILE_ID}{}", path.display()).into()
}

/// Fills `menu` with what can be done with a folder of the disk; only an attached one,
/// a `root`, can be detached.
pub(super) fn menu(
    menu: PopupMenu,
    folder: PathBuf,
    root: bool,
    panel: &WeakEntity<FilesPanel>,
) -> PopupMenu {
    let item = |id, title, icon, does| actions::item(id, title, icon, &folder, panel, does);
    let mut menu = menu.min_w(popup::MENU_WIDTH);
    if root {
        menu = menu
            .item(item(
                "folder-detach",
                "Detach",
                IconName::FolderX,
                FilesPanel::detach,
            ))
            .separator();
    }
    menu.item(item(
        "folder-copy-path",
        "Copy path",
        IconName::Copy,
        |_, folder, _, cx| {
            let text = folder.display().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        },
    ))
    .item(item(
        "folder-reveal",
        "Show in file manager",
        IconName::FolderOpen,
        |_, folder, _, cx| cx.reveal_path(folder),
    ))
}

impl FilesPanel {
    /// Lists the attached folders again, and reads again those that are open.
    pub(super) fn read_attached(&mut self, cx: &mut Context<Self>) {
        self.attached = project_store::read(cx, WorkspaceStore::load_attached_folders);
        let open = std::mem::take(&mut self.on_disk);
        for folder in open.into_keys() {
            let attached = self.attached.iter().any(|root| folder.starts_with(root));
            // One that is gone is closed.
            if attached && let Ok(found) = read_folder(&folder) {
                self.on_disk.insert(folder, found);
            }
        }
    }

    /// Reads the folder to open it, or forgets it and what is under it.
    pub(super) fn expand_on_disk(
        &mut self,
        folder: PathBuf,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        if !expanded {
            self.on_disk.retain(|open, _| !open.starts_with(&folder));
            return;
        }
        match read_folder(&folder) {
            Ok(found) => {
                self.on_disk.insert(folder, found);
            }
            Err(error) => {
                let notice = Notice::new(Level::Error, "Folder not read");
                notify(notice.detail(error.to_string()), cx);
            }
        }
    }

    /// Opens the folders that lead to `file`, if it is in an attached one.
    pub(super) fn open_down_to(&mut self, file: &QueryFile, cx: &mut Context<Self>) {
        let Some(directory) = file.directory() else {
            return;
        };
        let Some(root) = self
            .attached
            .iter()
            .find(|root| directory.starts_with(root))
        else {
            return;
        };
        let way: Vec<_> = directory
            .ancestors()
            .take_while(|folder| folder.starts_with(root))
            .map(Path::to_owned)
            .collect();
        for folder in way {
            self.expand_on_disk(folder, true, cx);
        }
    }

    pub(super) fn attached_items(&self) -> Vec<TreeItem> {
        let roots = self.attached.iter();
        roots.map(|root| self.folder_item(root)).collect()
    }

    fn folder_item(&self, folder: &Path) -> TreeItem {
        let id = folder_id(folder);
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        let item = TreeItem::new(id.clone(), name.to_string_lossy().into_owned());
        match self.on_disk.get(folder) {
            Some(found) => {
                let folders = found.folders.iter().map(|folder| self.folder_item(folder));
                let files = found.files.iter();
                let files =
                    files.map(|file| TreeItem::new(super::file_id(file), file.name().to_owned()));
                item.expanded(true).children(folders.chain(files))
            }
            // The tree opens only what has children; this one is never shown.
            None => item.child(TreeItem::new(format!("{id}/unread"), "")),
        }
    }

    /// Asks which folder to attach.
    pub(super) fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match chosen.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                Ok(Err(error)) => Err(error.to_string()),
                // The dialog went away with the app.
                Err(_) => Ok(None),
            };
            // The panel may be gone with its project.
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Some(folder)) => this.attach(&folder, cx),
                Ok(None) => {}
                Err(error) => notify(Notice::new(Level::Error, NOT_ATTACHED).detail(error), cx),
            });
        })
        .detach();
    }

    fn attach(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let mut attached = None;
        project_store::write_or_tell(NOT_ATTACHED, cx, |store, project| {
            attached = Some(store.attach_folder(project, folder)?);
            Ok(())
        });
        let Some(folder) = attached else {
            return;
        };
        let id = folder_id(&folder);
        self.expand_on_disk(folder, true, cx);
        self.refresh(cx);
        self.rebuild(Some(id), cx);
    }

    #[expect(clippy::ptr_arg, reason = "a menu item does things with a `&T`")]
    fn detach(&mut self, folder: &PathBuf, _: &mut Window, cx: &mut Context<Self>) {
        project_store::write_or_tell("Folder not detached", cx, |store, project| {
            store.detach_folder(project, folder)
        });
        self.refresh(cx);
    }
}
