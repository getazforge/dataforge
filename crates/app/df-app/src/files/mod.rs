//! The files dock: the project's query files under the data source each belongs to, and
//! the folders of the disk attached to the project. The editor area opens, renames and
//! deletes the files; this lists them.

mod actions;
mod attached;
mod row;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use df_core::workspace::{DiskFolder, QueryFile, QueryFileStore, QueryFolder};
use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{
    BasePanel, DockArea, DockLayout, DockPlacement, Panel, PanelEvent, panel_handle,
};
use gpui_kit::component::tree::{TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::{ActiveTheme, Disableable, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Sources;
use crate::dialog::message;
use crate::editor_area::{EditorArea, FilesChanged};
use crate::icons::icon_button;

const WIDTH: Pixels = px(280.);
/// The key context of the tree of files.
const CONTEXT: &str = "Files";

pub struct FilesPanel {
    store: QueryFileStore,
    /// Whose logos the folders have.
    sources: Entity<Sources>,
    /// Both hold this panel, one through the other.
    editors: WeakEntity<EditorArea>,
    area: WeakEntity<DockArea>,
    tree: Entity<TreeState>,
    folders: Vec<QueryFolder>,
    /// Why the files cannot be listed.
    error: Option<SharedString>,
    /// The tree's data source folders that are closed.
    collapsed: HashSet<SharedString>,
    /// The attached folders of the disk.
    attached: Vec<PathBuf>,
    /// The folders of the disk that are open, with what each held when it was read.
    on_disk: BTreeMap<PathBuf, DiskFolder>,
    /// The dock is open.
    shown: bool,
    /// Listens to the last dialog opened from here.
    prompt: Option<Subscription>,
    _subscriptions: [Subscription; 4],
}

/// Adds the dock to the right of the area, closed.
pub fn add_dock(
    store: QueryFileStore,
    sources: Entity<Sources>,
    editors: &Entity<EditorArea>,
    area: &Entity<DockArea>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<FilesPanel> {
    let right = DockPlacement::Right;
    let panel = cx.new(|cx| FilesPanel::new(store, sources, editors, area, cx));
    area.update(cx, |area, cx| {
        let layout = DockLayout::tabs().panel_view(panel_handle(panel.clone()), cx);
        area.set_dock(right, layout, window, cx);
        area.set_dock_size(right, WIDTH, window, cx);
        area.toggle_dock(right, window, cx);
    });
    // The project may open the dock again right now, before the panel hears of changes.
    let (opened, area) = (panel.clone(), area.clone());
    cx.defer(move |cx| opened.update(cx, |panel, cx| panel.follow_dock(&area, cx)));
    panel
}

impl FilesPanel {
    fn new(
        store: QueryFileStore,
        sources: Entity<Sources>,
        editors: &Entity<EditorArea>,
        area: &Entity<DockArea>,
        cx: &mut Context<Self>,
    ) -> Self {
        actions::bind_keys(cx);
        let tree = cx.new(|cx| TreeState::new(cx));
        let subscriptions = [
            cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| {
                let (id, expanded) = match event {
                    TreeEvent::Expanded(id) => (id, true),
                    TreeEvent::Collapsed(id) => (id, false),
                };
                this.set_expanded(id, expanded, cx);
                // What a folder of the disk holds is known only now.
                if attached::folder_of(id).is_some() {
                    this.rebuild(this.selected_id(cx), cx);
                }
            }),
            cx.observe(area, |this, area, cx| this.follow_dock(&area, cx)),
            cx.subscribe(editors, |this, _, _: &FilesChanged, cx| {
                // A closed dock lists them when it opens.
                if this.shown {
                    this.refresh(cx);
                }
            }),
            // Which file is the active tab's.
            cx.observe(editors, |_, _, cx| cx.notify()),
        ];
        Self {
            store,
            sources,
            editors: editors.downgrade(),
            area: area.downgrade(),
            tree,
            folders: Vec::new(),
            error: None,
            collapsed: HashSet::new(),
            attached: Vec::new(),
            on_disk: BTreeMap::new(),
            shown: false,
            prompt: None,
            _subscriptions: subscriptions,
        }
    }

    /// Opens the dock if it is closed, and moves the focus to the files.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The area is gone only while the window closes.
        let _ = self.area.update(cx, |area, cx| {
            // A zoomed panel covers the docks.
            area.set_zoomed_out(window, cx);
            if !area.is_dock_open(DockPlacement::Right) {
                area.toggle_dock(DockPlacement::Right, window, cx);
            }
        });
        self.focus_handle(cx).focus(window, cx);
    }

    /// Lists the files when the dock has been opened.
    fn follow_dock(&mut self, area: &Entity<DockArea>, cx: &mut Context<Self>) {
        let shown = area.read(cx).is_dock_open(DockPlacement::Right);
        if shown != std::mem::replace(&mut self.shown, shown) && shown {
            self.refresh(cx);
        }
    }

    /// Lists the files as they are on disk now.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.store.list() {
            Ok(folders) => {
                self.folders = folders;
                self.error = None;
            }
            Err(error) => {
                self.folders.clear();
                self.error = Some(error.to_string().into());
            }
        }
        self.read_attached(cx);
        let selected = self.selected_id(cx);
        self.rebuild(selected, cx);
    }

    fn selected_id(&self, cx: &App) -> Option<SharedString> {
        let item = self.tree.read(cx).selected_item()?;
        Some(item.id.clone())
    }

    /// Opens or closes a folder of either kind. One of the disk is read as it opens.
    fn set_expanded(&mut self, id: &SharedString, expanded: bool, cx: &mut Context<Self>) {
        if let Some(folder) = attached::folder_of(id) {
            self.expand_on_disk(folder, expanded, cx);
        } else if expanded {
            self.collapsed.remove(id);
        } else {
            self.collapsed.insert(id.clone());
        }
    }

    fn is_expanded(&self, id: &SharedString) -> bool {
        match attached::folder_of(id) {
            Some(folder) => self.on_disk.contains_key(&folder),
            None => !self.collapsed.contains(id),
        }
    }

    /// Replacing the tree's items drops its selection, so it is given again.
    fn rebuild(&mut self, selected: Option<SharedString>, cx: &mut Context<Self>) {
        let items = self.items();
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            let ix = selected.and_then(|id| tree.index_of(&id));
            tree.set_selected_index(ix, cx);
        });
        cx.notify();
    }

    /// The files beside the folders come after them, and the attached folders last.
    fn items(&self) -> Vec<TreeItem> {
        let mut loose = Vec::new();
        let mut items = Vec::new();
        for folder in &self.folders {
            let files = folder
                .files
                .iter()
                .map(|file| TreeItem::new(file_id(file), file.name().to_owned()));
            if folder.data_source.is_empty() {
                loose.extend(files);
                continue;
            }
            let id = folder_id(folder);
            let expanded = !self.collapsed.contains(&id);
            let item = TreeItem::new(id, folder.data_source.clone());
            items.push(item.expanded(expanded).children(files));
        }
        items.extend(loose);
        items.extend(self.attached_items());
        items
    }

    fn file(&self, id: &SharedString) -> Option<&QueryFile> {
        let of_sources = self.folders.iter().flat_map(|folder| &folder.files);
        let of_disk = self.on_disk.values().flat_map(|folder| &folder.files);
        let mut files = of_sources.chain(of_disk);
        files.find(|file| file_id(file) == *id)
    }

    /// The file of the active tab.
    fn active_file(&self, cx: &App) -> Option<QueryFile> {
        self.editors.upgrade()?.read(cx).active_file().cloned()
    }

    fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.collapsed.clear();
        let selected = self.selected_id(cx);
        self.rebuild(selected, cx);
    }

    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        self.collapsed = self.folders.iter().map(folder_id).collect();
        self.on_disk.clear();
        let selected = self.selected_id(cx);
        self.rebuild(selected, cx);
    }

    /// Selects the file of the active tab, opening its folder.
    fn select_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.active_file(cx) else {
            return;
        };
        let holds = |folder: &&QueryFolder| folder.files.contains(&file);
        if let Some(folder) = self.folders.iter().find(holds) {
            self.collapsed.remove(&folder_id(folder));
        }
        self.open_down_to(&file, cx);
        self.rebuild(Some(file_id(&file)), cx);
        self.tree.update(cx, |tree, cx| {
            if let Some(ix) = tree.selected_index() {
                tree.scroll_to_item(ix, ScrollStrategy::Center);
            }
            tree.focus(window, cx);
        });
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let no_sources = self.folders.is_empty();
        let empty = no_sources && self.attached.is_empty();
        let none_open = self.active_file(cx).is_none();
        h_flex()
            .flex_none()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .child(
                icon_button("files-new", IconName::FilePlus, "New file").on_click(cx.listener(
                    |this, _, window, cx| {
                        // The editor area is gone only while the window closes.
                        let _ = this
                            .editors
                            .update(cx, |editors, cx| editors.new_query_file(window, cx));
                    },
                )),
            )
            .child(
                icon_button("files-attach", IconName::FolderPlus, "Attach folder")
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
            .child(
                icon_button("files-refresh", IconName::RefreshCw, "Refresh")
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                icon_button(
                    "files-select-open",
                    IconName::LocateFixed,
                    "Select open file",
                )
                .disabled(none_open)
                .on_click(cx.listener(|this, _, window, cx| this.select_open(window, cx))),
            )
            .child(
                icon_button("files-expand", IconName::ChevronsUpDown, "Expand all")
                    // The disk's folders are read one at a time.
                    .disabled(no_sources)
                    .on_click(cx.listener(|this, _, _, cx| this.expand_all(cx))),
            )
            .child(
                icon_button("files-collapse", IconName::ChevronsDownUp, "Collapse all")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
            )
    }

    fn rows(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.entity().downgrade();
        let sources = self.sources.read(cx).iter();
        let engines: HashMap<_, _> = sources
            .map(|source| (source.source_name(), source.engine()))
            .collect();
        let menu_panel = panel.clone();
        tree(&self.tree, move |ix, entry, selected, _, cx| {
            row::row(ix, entry, &engines, &panel, cx).selected(selected)
        })
        .context_menu(move |_, entry, menu, _, cx| {
            let id = &entry.item().id;
            let Some(panel) = menu_panel.upgrade() else {
                return menu;
            };
            let panel = panel.read(cx);
            if let Some(file) = panel.file(id) {
                return actions::menu(menu, file, &menu_panel);
            }
            match attached::folder_of(id) {
                Some(folder) => {
                    let root = panel.attached.contains(&folder);
                    attached::menu(menu, folder, root, &menu_panel)
                }
                None => menu,
            }
        })
        .size_full()
    }
}

fn folder_id(folder: &QueryFolder) -> SharedString {
    let name = folder.files.first().map_or("", QueryFile::folder);
    format!("folder/{name}").into()
}

fn file_id(file: &QueryFile) -> SharedString {
    match file.directory() {
        Some(directory) => attached::file_id(&directory.join(file.name())),
        // Neither part has a `/`.
        None => format!("file/{}/{}", file.folder(), file.name()).into(),
    }
}

impl EventEmitter<PanelEvent> for FilesPanel {}

impl Focusable for FilesPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.tree.focus_handle(cx)
    }
}

impl BasePanel for FilesPanel {
    fn panel_name(&self) -> &'static str {
        "FilesPanel"
    }
}

impl Panel for FilesPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child("Files")
    }
}

impl Render for FilesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let line = match &self.error {
            Some(error) => Some(message("files-error", error.clone(), danger).into_any_element()),
            None if self.folders.is_empty() && self.attached.is_empty() => {
                Some(message("files-empty", "No query files".into(), muted).into_any_element())
            }
            None => None,
        };
        v_flex()
            .id("files")
            .test_support()
            .size_full()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::open_selected))
            .on_action(cx.listener(Self::rename_selected))
            .on_action(cx.listener(Self::delete_selected))
            .child(self.header(cx))
            .children(line.map(|line| div().px_3().py_1().text_sm().child(line)))
            // Also without files: it holds the focus.
            .child(div().flex_1().min_h_0().child(self.rows(cx)))
    }
}
