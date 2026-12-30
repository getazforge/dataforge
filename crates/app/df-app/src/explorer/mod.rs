mod actions;
mod column_form;
mod confirm;
mod connection;
mod ddl;
mod edit_table;
mod engine_tiles;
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
mod roots;
mod row;
mod schema_chooser;
mod shortcuts;
#[cfg(test)]
pub(crate) mod tests;
mod tools;
mod transfer;

use df_core::ObjectIndex;
use df_core::keymap::Action;
use df_driver_api::SchemaObjects;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::tree::{TreeEvent, TreeState, tree};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;

use crate::backend::{Backend, SourceKey, Sources};
use crate::output::OutputPanel;
use actions::OpenConfirmation;
pub use connection::Connection;
pub use ddl::DdlAnswered;
pub use engine_tiles::AddDataSourceRequested;
pub use model::Node;
use roots::Root;
pub(crate) use row::object_icon;
pub use shortcuts::{EditTable, bind_keys};

/// How much of the dock the keys of a store of keys take.
const KEYS_HEIGHT: DefiniteLength = relative(0.7);

/// A new query was chosen, on this source.
pub struct NewQueryRequested(pub Backend);

/// A new query file was chosen.
pub struct NewQueryFileRequested;

/// The data sources are to be edited, starting with this one.
pub struct DataSourcesRequested(pub String);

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
    index: ObjectIndex,
    /// A new index is being made, and whether something was listed since it began.
    indexing: bool,
    index_stale: bool,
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
            index: ObjectIndex::new(std::iter::empty::<(&str, Vec<(&str, &SchemaObjects)>)>()),
            indexing: false,
            index_stale: false,
            focus_handle: cx.focus_handle(),
            tree,
            sources,
            output,
            roots: Vec::new(),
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
        let Some((root, id)) = self.located(id) else {
            return;
        };
        let key = root.backend.key();
        if let Some(root) = self.root_mut(key) {
            root.model.collapse(&id);
        }
    }

    /// What can be searched without asking a server.
    pub fn index(&self) -> &ObjectIndex {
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

    /// Expands the object's schema, which is shown again if it was hidden, and its folder,
    /// selects it and scrolls to it.
    pub fn reveal(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        self.close_filter(cx);
        self.show_schema(node.source, &node.schema, cx);
        let Some(root) = self.root_mut(node.source) else {
            return;
        };
        let Some(id) = root.model.reveal(node) else {
            return;
        };
        self.rebuild_tree(Some(roots::scoped_id(node.source, &id)), cx);
        self.list_expanded(node.source, cx);
        self.tree.update(cx, |tree, cx| {
            if let Some(ix) = tree.selected_index() {
                tree.scroll_to_item(ix, ScrollStrategy::Center);
            }
            tree.focus(window, cx);
        });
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

    /// Selects the node at `ix` and opens its data.
    fn open(&mut self, ix: usize, id: &SharedString, cx: &mut Context<Self>) {
        self.tree
            .update(cx, |tree, cx| tree.set_selected_index(Some(ix), cx));
        if let Some(node) = self.node(id).cloned() {
            self.open_data(&node, cx);
        }
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl EventEmitter<NewQueryRequested> for ExplorerPanel {}

impl EventEmitter<NewQueryFileRequested> for ExplorerPanel {}

impl EventEmitter<DataSourcesRequested> for ExplorerPanel {}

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
            let this = this.clone();
            let id = entry.item().id.clone();
            // The explorer is gone only while the window closes.
            let shown = this
                .upgrade()
                .and_then(|this| row::Shown::of(&this, &id, cx));
            let badge = this
                .upgrade()
                .and_then(|this| schema_chooser::badge(&this, &id, cx));
            let opens = shown.as_ref().is_some_and(|shown| shown.kind.opens());
            let open = opens.then_some(move |cx: &mut App| {
                // The explorer is gone only while the window closes.
                let _ = this.update(cx, |this, cx| this.open(ix, &id, cx));
            });
            row::row(ix, entry, shown, open, badge, cx).selected(selected)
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
                .child(div().flex_1().min_h_0().child(rows))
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
            .child(content)
    }
}
