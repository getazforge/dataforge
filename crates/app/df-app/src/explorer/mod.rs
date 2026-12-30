mod actions;
mod bookmarks;
mod column_form;
mod confirm;
mod connection;
mod ddl;
mod documentation;
mod edit_table;
mod engine_tiles;
mod folders;
mod full_text;
mod keys;
mod listing;
mod menu;
mod model;
#[cfg(test)]
mod mongodb_tests;
#[cfg(test)]
mod mssql_tests;
#[cfg(test)]
mod mysql_tests;
mod new_index;
mod new_popup;
mod new_table;
pub use new_table::NewTableRequested;
mod roots;
mod row;
mod schema_chooser;
mod shortcuts;
#[cfg(test)]
pub(crate) mod tests;
mod tools;
mod transfer;

use std::collections::HashSet;
use std::sync::Arc;

use df_core::ObjectIndex;
use df_core::keymap::Action;
use df_core::workspace::ExplorerLayout;
use df_driver_api::SchemaObjects;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{TreeEvent, TreeState, tree};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;

use crate::backend::{Backend, ListedSchemas, SourceKey, Sources};
use crate::output::OutputPanel;
use crate::project_store;
use actions::OpenConfirmation;
pub use connection::Connection;
pub use ddl::DdlAnswered;
pub use engine_tiles::AddDataSourceRequested;
pub use model::Node;
use roots::Root;
pub(crate) use row::object_icon;
pub use shortcuts::{EditTable, SearchText, bind_keys};

/// How much of the dock the keys of a store of keys take.
const KEYS_HEIGHT: DefiniteLength = relative(0.7);

/// A new query was chosen, on this source.
pub struct NewQueryRequested(pub Backend);

/// A new query file was chosen.
pub struct NewQueryFileRequested;

/// The data sources are to be edited, starting with this one.
pub struct DataSourcesRequested(pub String);

/// What uses this object is wanted.
pub struct UsagesRequested(pub Node);

/// Every session of the source is to end.
pub struct DisconnectRequested(pub SourceKey);

/// The database explorer: a root per saved data source, with its schemas, and each one's
/// objects, through the core.
pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    tree: Entity<TreeState>,
    sources: Entity<Sources>,
    output: Entity<OutputPanel>,
    /// In the order of the sources.
    roots: Vec<Root>,
    /// The objects of the listed schemas, each connection named by its source's key.
    index: Arc<ObjectIndex>,
    /// A new index is being made, and whether something was listed since it began.
    indexing: bool,
    index_stale: bool,
    /// The folders of the sources, and the bookmarks.
    layout: ExplorerLayout,
    /// The items of the arrangement that were closed: they are open until then.
    closed: HashSet<SharedString>,
    /// What the bookmarks lead to, as the tree shows them.
    bookmarked: Vec<bookmarks::Target>,
    /// Shown as soon as its schema is listed.
    awaited: Option<Node>,
    filter: Option<tools::Filter>,
    /// What the "+" has open.
    popup: Option<new_popup::Open>,
    chooser: Option<schema_chooser::Open>,
    /// The last dialog a command opened.
    confirmation: Option<OpenConfirmation>,
    _tree_events: Subscription,
    _source_events: Subscription,
    /// The buttons follow the selection and the open table.
    _targets: [Subscription; 2],
}

impl ExplorerPanel {
    /// Connects nothing: a source's schemas are listed when its root is expanded or
    /// something is opened on it, and a table's columns, keys and indexes when that is
    /// expanded. Clicking a table or view opens it in the output dock, its chevron expands
    /// it, and right-clicking an object opens its menu.
    pub fn new(
        sources: Entity<Sources>,
        output: Entity<OutputPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let tree_events = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| match event {
            TreeEvent::Expanded(id) => this.expanded(id, cx),
            TreeEvent::Collapsed(id) => this.collapsed(id),
        });
        let source_events = cx.subscribe_in(&sources, window, |this, _, event, window, cx| {
            this.follow_sources(event, window, cx);
        });
        let targets = [
            cx.observe(&tree, |_, _, cx| cx.notify()),
            cx.observe(&output, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            index: Arc::new(ObjectIndex::new(std::iter::empty::<(
                &str,
                Vec<(&str, &SchemaObjects)>,
            )>())),
            indexing: false,
            index_stale: false,
            focus_handle: cx.focus_handle(),
            tree,
            sources,
            output,
            roots: Vec::new(),
            layout: project_store::read(cx, |store, project| store.load_explorer_layout(project)),
            closed: HashSet::new(),
            bookmarked: Vec::new(),
            awaited: None,
            filter: None,
            popup: None,
            chooser: None,
            confirmation: None,
            _tree_events: tree_events,
            _source_events: source_events,
            _targets: targets,
        };
        let backends: Vec<_> = this.sources.read(cx).iter().cloned().collect();
        for backend in backends {
            let root = this.new_root(backend, window, cx);
            this.roots.push(root);
        }
        this.rebuild_tree(None, cx);
        this
    }

    fn expanded(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        self.closed.remove(id);
        let Some((root, id)) = self.located(id) else {
            return;
        };
        let key = root.backend.key();
        let closed = root.connection == Connection::Closed;
        if id == model::SOURCE && closed {
            return self.touch(key, cx);
        }
        // What a schema holds is not in the tree until it is expanded.
        self.update_model(key, cx, |model| model.expand(&id));
    }

    fn collapsed(&mut self, id: &SharedString) {
        let Some((root, inner)) = self.located(id) else {
            self.closed.insert(id.clone());
            return;
        };
        let (key, id) = (root.backend.key(), inner);
        if let Some(root) = self.root_mut(key) {
            root.model.collapse(&id);
        }
    }

    /// What can be searched without asking a server.
    pub fn index(&self) -> &Arc<ObjectIndex> {
        &self.index
    }

    /// Every schema of the source, with what it holds if that is loaded.
    pub fn schemas(
        &self,
        source: SourceKey,
    ) -> impl Iterator<Item = (&str, Option<&SchemaObjects>)> {
        let schemas = self.root(source).map(|root| root.model.schemas());
        let schemas = schemas.into_iter().flatten();
        schemas.map(|(schema, objects)| (schema, objects.map(|objects| &**objects)))
    }

    /// The schemas of the source whose objects are loaded, each with what it holds.
    pub fn listed(&self, source: SourceKey) -> impl Iterator<Item = (&str, &SchemaObjects)> {
        let listed = self.root(source).map(|root| root.model.listed());
        let listed = listed.into_iter().flatten();
        listed.map(|(schema, objects)| (schema, objects.as_ref()))
    }

    /// [`Self::listed`], to be read elsewhere.
    pub fn listed_whole(&self, source: SourceKey) -> ListedSchemas {
        let listed = self.root(source).map(|root| root.model.listed());
        let listed = listed.into_iter().flatten();
        listed
            .map(|(schema, objects)| (schema.to_owned(), objects.clone()))
            .collect()
    }

    /// The selected node's source and its id there.
    fn selected(&self, cx: &App) -> Option<(&Root, SharedString)> {
        self.located(&self.tree.read(cx).selected_item()?.id)
    }

    /// The object selected in the tree; `None` also for a group or a placeholder.
    pub fn selected_node(&self, cx: &App) -> Option<&Node> {
        self.node(&self.tree.read(cx).selected_item()?.id)
    }

    /// The source `node` is on; `None` once it is not saved any more.
    pub fn backend_of(&self, node: &Node) -> Option<&Backend> {
        Some(&self.root(node.source)?.backend)
    }

    /// Shows the object in the tree, which takes the focus. `false` when it is not listed.
    pub fn reveal(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.close_filter(cx);
        let found = self.select_node(node, cx);
        if found {
            self.focus_selected(window, cx);
        }
        found
    }

    /// [`Self::reveal`], once the object's schema is listed if it is not yet.
    fn reveal_listed(&mut self, node: Node, window: &mut Window, cx: &mut Context<Self>) {
        if self.reveal(&node, window, cx) {
            return;
        }
        let schema = model::schema_id(&node.schema);
        self.touch(node.source, cx);
        self.update_model(node.source, cx, |model| model.expand(&schema));
        self.awaited = Some(node);
    }

    fn reveal_awaited(&mut self, key: SourceKey, schema: &str, cx: &mut Context<Self>) {
        let awaited = self
            .awaited
            .take_if(|node| node.source == key && node.schema == schema);
        if let Some(node) = awaited {
            self.select_node(&node, cx);
        }
    }

    /// Expands the object's schema, which is shown again if it was hidden, and the folders
    /// it is in, selects it and scrolls to it. `false` when it is not listed.
    fn select_node(&mut self, node: &Node, cx: &mut Context<Self>) -> bool {
        self.show_schema(node.source, &node.schema, cx);
        let root = self.root_mut(node.source);
        let Some(id) = root.and_then(|root| root.model.reveal(node)) else {
            return false;
        };
        self.open_folders_of(node.source);
        self.rebuild_tree(Some(roots::scoped_id(node.source, &id)), cx);
        self.list_expanded(node.source, cx);
        self.scroll_to_selected(cx);
        true
    }

    fn scroll_to_selected(&self, cx: &mut Context<Self>) {
        self.tree.update(cx, |tree, _| {
            if let Some(ix) = tree.selected_index() {
                tree.scroll_to_item(ix, ScrollStrategy::Center);
            }
        });
    }

    fn focus_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_selected(cx);
        self.tree.update(cx, |tree, cx| tree.focus(window, cx));
    }

    /// Opens a table or view in the output dock.
    pub fn open_data(&mut self, node: &Node, cx: &mut Context<Self>) {
        let Some(backend) = self.backend_of(node).filter(|_| node.opens()).cloned() else {
            return;
        };
        self.touch(backend.key(), cx);
        self.output.update(cx, |output, cx| {
            output.open_table(backend, &node.schema, &node.name, cx)
        });
    }

    /// Selects the item at `ix` and opens its data, or goes where the bookmark leads.
    fn open(&mut self, ix: usize, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.tree
            .update(cx, |tree, cx| tree.set_selected_index(Some(ix), cx));
        if let Some(target) = self.bookmarked(id).cloned() {
            self.follow_bookmark(&target, window, cx);
        } else if let Some(node) = self.node(id).cloned() {
            self.open_data(&node, cx);
        }
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl EventEmitter<NewQueryRequested> for ExplorerPanel {}

impl EventEmitter<NewQueryFileRequested> for ExplorerPanel {}

impl EventEmitter<DataSourcesRequested> for ExplorerPanel {}

impl EventEmitter<UsagesRequested> for ExplorerPanel {}

impl EventEmitter<DisconnectRequested> for ExplorerPanel {}

impl EventEmitter<DdlAnswered> for ExplorerPanel {}

impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ExplorerPanel {
    fn panel_name(&self) -> &'static str {
        "ExplorerPanel"
    }
}

impl Panel for ExplorerPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child("Explorer")
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let panel = this.clone();
        let rows = tree(&self.tree, move |ix, entry, selected, _, cx| {
            // The explorer is gone only while the window closes.
            match this.upgrade() {
                Some(this) => row::row(ix, entry, &this, cx).selected(selected),
                None => ListItem::new(ix),
            }
        })
        .context_menu(move |_, entry, menu, window, cx| {
            menu::build(menu, &entry.item().id, &panel, window, cx)
        })
        .size_full();
        let content = if self.sources.read(cx).nothing_saved() {
            self.engine_tiles(cx).into_any_element()
        } else {
            // The keys of the source selected are under the tree.
            let keys = self
                .current_root(cx)
                .filter(|root| root.connection != Connection::Closed)
                .and_then(|root| root.keys.clone());
            v_flex()
                .size_full()
                .child(self.tools(cx))
                .child(folders::drops_at_top(div().flex_1().min_h_0(), cx).child(rows))
                .children(keys.map(|keys| {
                    div()
                        .flex_none()
                        .h(KEYS_HEIGHT)
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(keys)
                }))
                .into_any_element()
        };
        div()
            .id("explorer")
            .test_support()
            .size_full()
            .key_context(shortcuts::CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(
                cx.listener(|this, _: &shortcuts::New, window, cx| this.open_new(window, cx)),
            )
            .on_action(cx.listener(|this, _: &shortcuts::Refresh, _, cx| this.refresh_selected(cx)))
            .on_action(cx.listener(|this, _: &shortcuts::OpenData, window, cx| {
                this.run_on_selected(Action::OpenData.id(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &shortcuts::Document, window, cx| {
                this.run_on_selected(Action::QuickDocumentation.id(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &shortcuts::FindUsages, window, cx| {
                this.run_on_selected(Action::FindUsages.id(), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &shortcuts::ToggleBookmark, _, cx| this.toggle_selected(cx)),
            )
            .on_action(
                cx.listener(|this, _: &shortcuts::MoveToFolder, window, cx| {
                    this.move_selected(window, cx)
                }),
            )
            .child(content)
    }
}
