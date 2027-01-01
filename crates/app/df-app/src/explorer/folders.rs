//! The folders the data sources are arranged in: their part of the tree, and moving what
//! is in it by the menu, a shortcut or the pointer.

mod menu;

use df_core::workspace::{ExplorerLayout, FOLDER_SEPARATOR, FolderError, parent_folder};
use gpui_kit::component::tree::TreeItem;
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::*;

use super::ExplorerPanel;
use super::actions::OpenConfirmation;
use super::model::{SEP, SOURCE};
use super::roots::scoped_id;
use crate::backend::SourceKey;
use crate::dialog::open_dialog;
use crate::form_layout::dragged_label;
use crate::layouts::prompt::{PromptView, Submitted};
use crate::notifications::{Level, Notice, notify};
use crate::project_store;
pub(super) use menu::{folder_menu, item, move_submenu};

const FOLDER: &str = "folder";

/// What has a place in the arrangement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Arranged {
    Source(SourceKey),
    /// By its path.
    Folder(String),
}

/// What is being dragged, which is also what follows the pointer.
#[derive(Clone)]
pub(super) struct Dragged {
    what: Arranged,
    name: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        dragged_label(self.name.clone(), cx)
    }
}

pub(super) fn folder_id(path: &str) -> SharedString {
    format!("{FOLDER}{SEP}{path}").into()
}

/// The path of the folder whose item is `id`.
pub(super) fn folder_path(id: &str) -> Option<&str> {
    id.strip_prefix(FOLDER)?.strip_prefix(SEP)
}

fn name_of(path: &str) -> &str {
    path.rsplit(FOLDER_SEPARATOR).next().unwrap_or(path)
}

fn joined(folder: Option<&str>, name: &str) -> String {
    match folder {
        Some(folder) => format!("{folder}{FOLDER_SEPARATOR}{name}"),
        None => name.to_owned(),
    }
}

/// The items of a source, and the folder it is in.
pub(super) type Placed = (Option<String>, Vec<TreeItem>);

impl ExplorerPanel {
    /// The items in `folder`, or at the top: its folders, then its sources, which are taken
    /// out of `sources`. A filter opens the folders and leaves out those without a source.
    pub(super) fn arrange(
        &self,
        folder: Option<&str>,
        filtered: bool,
        sources: &mut Vec<Placed>,
    ) -> Vec<TreeItem> {
        let folders = self.layout.folders();
        let folders = folders.filter(|path| parent_folder(path) == folder);
        let mut items: Vec<_> = folders
            .map(|path| {
                let id = folder_id(path);
                let open = filtered || !self.closed.contains(&id);
                TreeItem::new(id, name_of(path).to_owned())
                    .children(self.arrange(Some(path), filtered, sources))
                    .expanded(open)
            })
            .filter(|item| !filtered || item.is_folder())
            .collect();
        let here = sources.extract_if(.., |(placed, _)| placed.as_deref() == folder);
        items.extend(here.flat_map(|(_, items)| items));
        items
    }

    /// What the item `id` stands for in the arrangement; `None` for what is in a source.
    pub(super) fn arranged(&self, id: &str) -> Option<Arranged> {
        if let Some(path) = folder_path(id) {
            return Some(Arranged::Folder(path.to_owned()));
        }
        let (root, id) = self.located(id)?;
        (id == SOURCE).then(|| Arranged::Source(root.backend.key()))
    }

    pub(super) fn selected_arranged(&self, cx: &App) -> Option<Arranged> {
        self.arranged(&self.tree.read(cx).selected_item()?.id)
    }

    /// The folder it is in; `None` at the top.
    fn folder_of<'a>(&'a self, what: &'a Arranged) -> Option<&'a str> {
        match what {
            Arranged::Source(key) => self.source_folder(*key),
            Arranged::Folder(path) => parent_folder(path),
        }
    }

    fn source_folder(&self, key: SourceKey) -> Option<&str> {
        let name = self.root(key)?.backend.source_name();
        self.layout.folder_of(&name)
    }

    /// Changes how the explorer is arranged, for the open project too.
    pub(super) fn change_layout<T>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ExplorerLayout) -> T,
    ) -> T {
        let before = self.layout.clone();
        let changed = change(&mut self.layout);
        if self.layout != before {
            project_store::write(cx, |store, project| {
                store.save_explorer_layout(project, &self.layout)
            });
            self.refresh_tree(cx);
        }
        changed
    }

    /// Puts it in `folder`, which is made if it is not there, or at the top, and selects it.
    fn place(
        &mut self,
        what: &Arranged,
        folder: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<(), FolderError> {
        let id = match what {
            Arranged::Source(key) => {
                let Some(root) = self.root(*key) else {
                    return Ok(());
                };
                let name = root.backend.source_name();
                self.change_layout(cx, |layout| layout.place(&name, folder))?;
                scoped_id(*key, SOURCE)
            }
            Arranged::Folder(path) => {
                let to = joined(folder, name_of(path));
                self.change_layout(cx, |layout| layout.rename_folder(path, &to))?;
                folder_id(&to)
            }
        };
        if let Some(folder) = folder {
            self.open_folder(folder);
        }
        self.rebuild_tree(Some(id), cx);
        Ok(())
    }

    /// Opens the folder and those that hold it.
    fn open_folder(&mut self, path: &str) {
        let mut next = Some(path);
        while let Some(path) = next {
            self.closed.remove(&folder_id(path));
            next = parent_folder(path);
        }
    }

    /// Opens the folders the source is in.
    pub(super) fn open_folders_of(&mut self, key: SourceKey) {
        let folder = self.source_folder(key).map(str::to_owned);
        if let Some(folder) = folder {
            self.open_folder(&folder);
        }
    }

    /// Puts what was dragged in the folder it is over, beside the source it is over, or at
    /// the top.
    fn drop_on(&mut self, dragged: &Arranged, over: Option<&Arranged>, cx: &mut Context<Self>) {
        let folder = match over {
            Some(Arranged::Folder(path)) => Some(path.clone()),
            Some(source) => self.folder_of(source).map(str::to_owned),
            None => None,
        };
        if let Err(error) = self.place(dragged, folder.as_deref(), cx) {
            return not_moved(&error, cx);
        }
        if let (Arranged::Source(key), Some(Arranged::Source(other))) = (dragged, over) {
            self.reorder(*key, *other, cx);
        }
    }

    fn reorder(&mut self, key: SourceKey, other: SourceKey, cx: &mut Context<Self>) {
        let moved = self
            .sources
            .update(cx, |sources, cx| sources.move_to(key, other, cx));
        if let Err(error) = moved {
            not_moved(&error, cx);
        }
    }

    /// The sources just above and below the source in its folder.
    fn neighbours(&self, key: SourceKey) -> [Option<SourceKey>; 2] {
        let folder = self.source_folder(key);
        let keys = self.roots.iter().map(|root| root.backend.key());
        let keys: Vec<_> = keys
            .filter(|key| self.source_folder(*key) == folder)
            .collect();
        let Some(position) = keys.iter().position(|other| *other == key) else {
            return [None, None];
        };
        let above = position.checked_sub(1).and_then(|above| keys.get(above));
        [above.copied(), keys.get(position + 1).copied()]
    }

    /// Asks for the folder to move the selected source or folder to.
    pub fn move_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(what) = self.selected_arranged(cx) {
            self.ask_folder(what, window, cx);
        }
    }

    /// Whether [`Self::move_selected`] has something to move.
    pub fn moves_selected(&self, cx: &App) -> bool {
        self.selected_arranged(cx).is_some()
    }

    fn ask_folder(&mut self, what: Arranged, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder_of(&what).unwrap_or_default().to_owned();
        let ask = ("Move to folder", "Move");
        self.ask(ask, &folder, window, cx, move |this, path, cx| {
            let folder = (!path.trim().is_empty()).then_some(path);
            this.place(&what, folder, cx)
        });
    }

    fn new_folder(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let ask = ("New folder", "Create");
        self.ask(ask, "", window, cx, move |this, name, cx| {
            // Without a name there is nothing to make, whatever would hold it.
            let path = match name.trim() {
                "" => String::new(),
                name => joined(parent.as_deref(), name),
            };
            let path = this.change_layout(cx, |layout| layout.create_folder(&path))?;
            this.open_folder(&path);
            this.rebuild_tree(Some(folder_id(&path)), cx);
            Ok::<_, FolderError>(())
        });
    }

    fn rename_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let ask = ("Rename folder", "Rename");
        let current = name_of(&path).to_owned();
        self.ask(ask, &current, window, cx, move |this, name, cx| {
            let to = match name.trim() {
                "" => String::new(),
                name => joined(parent_folder(&path), name),
            };
            this.change_layout(cx, |layout| layout.rename_folder(&path, &to))?;
            this.rebuild_tree(Some(folder_id(&to)), cx);
            Ok::<_, FolderError>(())
        });
    }

    /// [`Self::prompt`] for a name, from `current` on.
    pub(super) fn ask<E: ToString>(
        &mut self,
        (title, action): (&'static str, &'static str),
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Self, &str, &mut Context<Self>) -> Result<(), E> + 'static,
    ) {
        let view = cx.new(|cx| PromptView::name(current, action, window, cx));
        self.prompt(title, &view, window, cx, does);
    }

    /// Opens a dialog on `view`, which does `does` once submitted and stays to say why it
    /// was refused.
    pub(super) fn prompt<E: ToString>(
        &mut self,
        title: &'static str,
        view: &Entity<PromptView>,
        window: &mut Window,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Self, &str, &mut Context<Self>) -> Result<(), E> + 'static,
    ) {
        let dialog = open_dialog(title.into(), view, window, cx);
        let events = cx.subscribe_in(
            view,
            window,
            move |this, view, Submitted(typed), window, cx| match does(this, typed, cx) {
                Ok(()) => window.close_dialog_by_id(dialog, cx),
                Err(error) => view.update(cx, |view, cx| {
                    crate::dialog::DialogBody::failed(view, error.to_string(), cx);
                }),
            },
        );
        self.confirmation = Some(OpenConfirmation { _events: events });
    }
}

fn not_moved(error: &impl ToString, cx: &mut App) {
    notify(
        Notice::new(Level::Error, "Not moved").detail(error.to_string()),
        cx,
    );
}

/// Lets the row of a source or a folder be dragged. It takes what is dropped on it, as
/// does whatever is shown of a source.
pub(super) fn drags(
    row: Stateful<Div>,
    item: &TreeItem,
    panel: &Entity<ExplorerPanel>,
    cx: &App,
) -> Stateful<Div> {
    let explorer = panel.read(cx);
    let arranged = explorer.arranged(&item.id);
    let in_source = || {
        let (root, _) = explorer.located(&item.id)?;
        Some(Arranged::Source(root.backend.key()))
    };
    let Some(over) = arranged.clone().or_else(in_source) else {
        return row;
    };
    let row = match arranged {
        Some(what) => {
            let name = item.label.clone();
            row.on_drag(Dragged { what, name }, |dragged, _, _, cx| {
                cx.new(|_| dragged.clone())
            })
        }
        None => row,
    };
    let (target, panel) = (cx.theme().drop_target, panel.downgrade());
    row.drag_over::<Dragged>(move |style, _, _, _| style.bg(target))
        .on_drop(move |dragged: &Dragged, _, cx| {
            // The explorer is gone only while the window closes.
            let _ = panel.update(cx, |this, cx| {
                this.drop_on(&dragged.what, Some(&over), cx);
            });
        })
}

/// Takes to the top what is dropped below the rows.
pub(super) fn drops_at_top(area: Div, cx: &mut Context<ExplorerPanel>) -> Div {
    area.on_drop(cx.listener(|this, dragged: &Dragged, _, cx| {
        this.drop_on(&dragged.what, None, cx);
    }))
}
