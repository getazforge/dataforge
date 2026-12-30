//! The part of the tree each data source has: its connection, and what is listed of it.
//! Everything asked of a source is answered to its own root, or to none once its sessions
//! have ended.

use df_driver_api::Engine;
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

use super::bookmarks::Target;
use super::documentation::Documents;
use super::folders::Placed;
use super::keys::KeysPanel;
use super::model::{SEP, SOURCE, TreeModel};
use super::{Connection, ExplorerPanel, Node};
use crate::backend::{Backend, SourceEvent, SourceKey};
use crate::notifications::{Level, Notice, notify};
use crate::project_store;

pub(super) struct Root {
    pub backend: Backend,
    /// The source's name when it was last shown.
    name: String,
    pub model: TreeModel,
    pub connection: Connection,
    /// Of a source that has keys instead of tables.
    pub keys: Option<Entity<KeysPanel>>,
    pub documents: Documents,
    /// Bumped when its sessions end, so that what was asked of them is dropped.
    pub generation: u64,
    /// The schemas nobody has expanded are being listed.
    pub listing: bool,
    _lost: Task<()>,
}

impl Root {
    /// Why it is not connected, if it should be.
    pub fn failure(&self) -> Option<&str> {
        let failed = self.connection == Connection::Failed;
        failed.then(|| self.model.failure().unwrap_or("Connection lost"))
    }

    /// Takes the name the source has now, for the open project too. Answers with the one it
    /// had and the new one.
    fn follow_name(&mut self, cx: &mut Context<ExplorerPanel>) -> Option<(String, String)> {
        let source = self.backend.source().ok()?;
        self.model.name(&source.name, source.database_node());
        if self.name == source.name {
            return None;
        }
        let before = std::mem::replace(&mut self.name, source.name.clone());
        self.save_hidden(cx);
        Some((before, source.name))
    }

    pub fn save_hidden(&self, cx: &mut Context<ExplorerPanel>) {
        project_store::write(cx, |store, project| {
            store.save_hidden_schemas(project, &self.name, self.model.hidden())
        });
    }
}

impl ExplorerPanel {
    pub(super) fn new_root(
        &self,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Root {
        let (key, name) = (backend.key(), backend.source_name());
        let source = backend.source().ok();
        let database = source.as_ref().and_then(|source| source.database_node());
        let mut model = TreeModel::of(key, &name, database);
        model.set_hidden(project_store::read(cx, |store, project| {
            store.load_hidden_schemas(project, &name)
        }));
        let keys = match backend.engine() {
            Engine::MongoDb => {
                model.call_tables("collections");
                None
            }
            Engine::Redis => {
                model.list_keys();
                Some(self.new_keys(&backend, window, cx))
            }
            _ => None,
        };
        let watched = backend.clone();
        let lost = cx.spawn(async move |this, cx| {
            loop {
                watched.connection_lost().await;
                // The explorer is gone only with its project.
                if this.update(cx, |this, cx| this.lost(key, cx)).is_err() {
                    return;
                }
            }
        });
        Root {
            backend,
            name,
            model,
            connection: Connection::Closed,
            keys,
            documents: Documents::default(),
            generation: 0,
            listing: false,
            _lost: lost,
        }
    }

    fn new_keys(
        &self,
        backend: &Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<KeysPanel> {
        let (backend, output) = (backend.clone(), self.output.clone());
        cx.new(|cx| KeysPanel::new(backend, output, window, cx))
    }

    pub(super) fn follow_sources(
        &mut self,
        event: &SourceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *event {
            SourceEvent::Listed => self.list_sources(window, cx),
            SourceEvent::Ended { key, reopen } => self.ended(key, reopen, window, cx),
        }
    }

    /// Shows the sources there are now. One that was there keeps its part of the tree.
    fn list_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backends: Vec<_> = self.sources.read(cx).iter().cloned().collect();
        let mut before = std::mem::take(&mut self.roots);
        let mut renamed = Vec::new();
        for backend in backends {
            let known = before.iter().position(|root| root.backend == backend);
            let root = match known {
                Some(position) => {
                    let mut root = before.swap_remove(position);
                    renamed.extend(root.follow_name(cx));
                    root
                }
                None => self.new_root(backend, window, cx),
            };
            self.roots.push(root);
        }
        self.change_layout(cx, |layout| {
            for gone in before {
                layout.remove_source(&gone.name);
            }
            layout.rename_sources(&renamed);
        });
        self.refresh_tree(cx);
        self.index_objects(cx);
    }

    /// The source's sessions ended. When the user did not ask for it, it connects again.
    fn ended(&mut self, key: SourceKey, reopen: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(position) = self.position(key) else {
            return;
        };
        let backend = self.roots[position].backend.clone();
        let is_redis = self.roots[position].keys.is_some();
        let keys = is_redis.then(|| self.new_keys(&backend, window, cx));
        let root = &mut self.roots[position];
        root.keys = keys;
        root.generation += 1;
        root.listing = false;
        root.model.forget();
        root.documents.clear();
        let connected = std::mem::take(&mut root.connection) != Connection::Closed;
        if reopen && connected {
            self.connect(key, cx);
        } else {
            root.model.collapse(&SOURCE.into());
        }
        self.refresh_tree(cx);
        self.index_objects(cx);
    }

    fn position(&self, key: SourceKey) -> Option<usize> {
        self.roots.iter().position(|root| root.backend.key() == key)
    }

    pub(super) fn root(&self, key: SourceKey) -> Option<&Root> {
        self.roots.get(self.position(key)?)
    }

    pub(super) fn root_mut(&mut self, key: SourceKey) -> Option<&mut Root> {
        let position = self.position(key)?;
        self.roots.get_mut(position)
    }

    /// The root that holds the item `id` of the tree, and the item's id in its model.
    pub(super) fn located(&self, id: &str) -> Option<(&Root, SharedString)> {
        let (key, id) = id.split_once(SEP)?;
        let root = self.root(SourceKey::read(key)?)?;
        Some((root, id.to_owned().into()))
    }

    /// The object the item `id` stands for, in its source or among the bookmarks.
    pub(super) fn node(&self, id: &str) -> Option<&Node> {
        if let Some(Target::Object(node)) = self.bookmarked(id) {
            return Some(node);
        }
        let (root, id) = self.located(id)?;
        root.model.node(&id)
    }

    /// The root of the selected node, or else the first.
    pub(super) fn current_root(&self, cx: &App) -> Option<&Root> {
        let selected = self.selected(cx).map(|(root, _)| root);
        let bookmarked = || {
            let id = &self.tree.read(cx).selected_item()?.id;
            self.root(self.bookmarked(id)?.source())
        };
        selected.or_else(bookmarked).or(self.roots.first())
    }

    /// The source of the selected node, or else the first.
    pub fn current(&self, cx: &App) -> Backend {
        match self.current_root(cx) {
            Some(root) => root.backend.clone(),
            None => self.sources.read(cx).first(),
        }
    }

    pub fn sources(&self) -> impl Iterator<Item = &Backend> {
        self.roots.iter().map(|root| &root.backend)
    }

    /// `None` for a source that is not saved any more.
    pub fn connection(&self, key: SourceKey) -> Option<Connection> {
        Some(self.root(key)?.connection)
    }

    /// Connects the source and opens its root, unless it was asked for before.
    pub fn touch(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        if let Some(root) = self.root_mut(key)
            && root.connection == Connection::Closed
        {
            root.model.expand(&SOURCE.into());
            self.connect(key, cx);
        }
    }

    /// Lists the source's schemas, on a new session when the last was lost.
    pub fn connect(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        let Some(root) = self.root_mut(key) else {
            return;
        };
        if root.backend.source().is_err() {
            return;
        }
        if root.connection == Connection::Failed {
            root.backend.reconnect();
        }
        root.connection = Connection::Opening;
        // What was listed stays in sight meanwhile, and why nothing was does not.
        if root.model.failure().is_some() {
            root.model.forget();
        }
        self.list_schemas(key, cx);
        self.refresh_tree(cx);
    }

    /// Says once that an open connection is gone; the tree stays as it was last read. A
    /// source that never connected says so by itself.
    fn lost(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        let Some(root) = self.root_mut(key) else {
            return;
        };
        if root.connection != Connection::Open {
            return;
        }
        root.connection = Connection::Failed;
        let source = root.name.clone();
        cx.notify();
        let this = cx.weak_entity();
        let notice = Notice::new(Level::Error, "Connection lost")
            .detail(source)
            .action("Reconnect", move |_, cx| {
                // The explorer is gone only with its project.
                let _ = this.update(cx, |this, cx| this.connect(key, cx));
            });
        notify(notice, cx);
    }

    pub(super) fn list_schemas(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        let Some(root) = self.root(key) else {
            return;
        };
        let (schemas, generation) = (root.backend.schemas(), root.generation);
        cx.spawn(async move |this, cx| {
            let schemas = schemas.await;
            this.update(cx, |this, cx| {
                let Some(root) = this.asked(key, generation) else {
                    return;
                };
                root.connection = match schemas {
                    Ok(_) => Connection::Open,
                    Err(_) => Connection::Failed,
                };
                let keys = root.keys.clone();
                root.model.set_schemas(schemas.clone());
                if let Some(keys) = keys {
                    keys.update(cx, |keys, cx| keys.set_databases(schemas, cx));
                }
                this.refresh_tree(cx);
                this.index_objects(cx);
                this.list_in_background(key, cx);
            })
        })
        .detach();
    }

    /// The root, unless its sessions have ended since `generation`.
    pub(super) fn asked(&mut self, key: SourceKey, generation: u64) -> Option<&mut Root> {
        self.root_mut(key)
            .filter(|root| root.generation == generation)
    }

    /// Changes what the source's model shows.
    pub(super) fn update_model(
        &mut self,
        key: SourceKey,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TreeModel),
    ) {
        if let Some(root) = self.root_mut(key) {
            change(&mut root.model);
            self.refresh_tree(cx);
            self.list_in_background(key, cx);
        }
    }

    pub(super) fn update_models(
        &mut self,
        cx: &mut Context<Self>,
        change: impl Fn(&mut TreeModel),
    ) {
        for root in &mut self.roots {
            change(&mut root.model);
        }
        self.refresh_tree(cx);
    }

    /// Rebuilds the tree, with the same node selected, and asks for what it has open.
    pub(super) fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        let selected = self.tree.read(cx).selected_item();
        let selected = selected.map(|item| item.id.clone());
        self.rebuild_tree(selected, cx);
        let keys: Vec<_> = self.roots.iter().map(|root| root.backend.key()).collect();
        for key in keys {
            self.list_expanded(key, cx);
        }
        cx.notify();
    }

    /// Replacing the tree's items drops its selection, so it is given again.
    pub(super) fn rebuild_tree(&mut self, selected: Option<SharedString>, cx: &mut Context<Self>) {
        let items = self.items(cx);
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            let ix = selected.and_then(|id| tree.index_of(&id));
            tree.set_selected_index(ix, cx);
        });
    }

    pub(super) fn items(&mut self, cx: &App) -> Vec<TreeItem> {
        if let Some(why) = self.sources.read(cx).missing() {
            return vec![TreeItem::new("unavailable", why.to_owned())];
        }
        let roots = self.roots.iter_mut();
        let mut sources: Vec<Placed> = roots
            .map(|root| {
                let key = root.backend.key();
                let items = root.model.items().into_iter();
                let folder = self.layout.folder_of(&root.backend.source_name());
                let items = items.map(|item| scoped(key, item)).collect();
                (folder.map(str::to_owned), items)
            })
            .collect();
        let filtered = self.is_filtered(cx);
        let bookmarks = self.bookmark_items().filter(|_| !filtered);
        let sources = self.arrange(None, filtered, &mut sources);
        bookmarks.into_iter().chain(sources).collect()
    }
}

/// The id in the tree of the item `id` of a source's model.
pub(super) fn scoped_id(key: SourceKey, id: &str) -> SharedString {
    format!("{key}{SEP}{id}").into()
}

fn scoped(key: SourceKey, mut item: TreeItem) -> TreeItem {
    item.id = scoped_id(key, &item.id);
    let children = std::mem::take(&mut item.children).into_iter();
    item.children = children.map(|child| scoped(key, child)).collect();
    item
}
