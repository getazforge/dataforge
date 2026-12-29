mod actions;
mod column_form;
mod confirm;
mod ddl;
mod edit_table;
mod engine_tiles;
mod keys;
mod menu;
mod model;
#[cfg(test)]
mod mongodb_tests;
#[cfg(test)]
mod mssql_tests;
#[cfg(test)]
mod mysql_tests;
mod new_popup;
mod new_table;
mod row;
mod schema_chooser;
mod shortcuts;
#[cfg(test)]
pub(crate) mod tests;
mod tools;

use df_core::ObjectIndex;
use df_core::keymap::Action;
use df_driver_api::{Engine, SchemaObjects};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::tree::{TreeEvent, TreeState, tree};
use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::backend::Backend;
use crate::output::OutputPanel;
use crate::project_store;
use actions::OpenConfirmation;
pub use actions::can_run;
pub use ddl::DdlAnswered;
pub use engine_tiles::AddDataSourceRequested;
use keys::KeysPanel;
pub use model::{Connection, Node};
use model::{Kind, TreeModel, Unlisted};
pub(crate) use row::object_icon;
pub use shortcuts::bind_keys;

/// New query was chosen on an object.
pub struct NewQueryRequested;

/// A new query file was chosen.
pub struct NewQueryFileRequested;

/// The data sources are to be edited.
pub struct DataSourcesRequested;

/// The database explorer: the schemas, and each one's objects, through the core.
pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    tree: Entity<TreeState>,
    backend: Backend,
    output: Entity<OutputPanel>,
    model: TreeModel,
    /// The objects of the listed schemas, rebuilt when a listing changes.
    index: ObjectIndex,
    /// The engine whose syntax confirmed statements are written in.
    engine: Engine,
    /// Whether the engine tiles are shown in place of the tree.
    offers_engines: bool,
    filter: Option<tools::Filter>,
    /// What the "+" has open.
    popup: Option<new_popup::Open>,
    chooser: Option<schema_chooser::Open>,
    /// What replaces the tree's own state since the connection was lost, until the
    /// schemas are listed again.
    lost: Option<Connection>,
    /// Shown in place of the tree on an engine that has keys instead of tables. The model
    /// then holds the databases alone.
    keys: Option<Entity<KeysPanel>>,
    /// The last dialog a command opened.
    confirmation: Option<OpenConfirmation>,
    _tree_events: Subscription,
    /// The buttons follow the selection and the open table.
    _targets: [Subscription; 2],
}

impl ExplorerPanel {
    /// Lists the schemas now; a schema's objects, and a table's columns, keys and indexes,
    /// when it is expanded. Clicking a table or view opens it in the output dock, its
    /// chevron expands it, and right-clicking an object opens its menu.
    pub fn new(
        backend: Backend,
        engine: Engine,
        output: Entity<OutputPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let keys = (engine == Engine::Redis).then(|| {
            let (backend, output) = (backend.clone(), output.clone());
            cx.new(|cx| KeysPanel::new(backend, output, window, cx))
        });
        let mut model = match backend.source() {
            Ok(source) => TreeModel::of(&source.name, source.database_node()),
            Err(why) => TreeModel::unavailable(why),
        };
        if engine == Engine::MongoDb {
            model.call_tables("collections");
        }
        let source = backend.source_name();
        model.set_hidden(project_store::read(cx, |store, project| {
            store.load_hidden_schemas(project, &source)
        }));
        let tree = cx.new(|cx| TreeState::new(cx).items(model.items()));
        let tree_events = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| match event {
            TreeEvent::Expanded(id) => this.expanded(id, cx),
            TreeEvent::Collapsed(id) => this.model.collapse(id),
        });
        let targets = [
            cx.observe(&tree, |_, _, cx| cx.notify()),
            cx.observe(&output, |_, _, cx| cx.notify()),
        ];
        let this = Self {
            index: index(&model),
            focus_handle: cx.focus_handle(),
            tree,
            backend,
            output,
            model,
            engine,
            offers_engines: false,
            filter: None,
            popup: None,
            chooser: None,
            lost: None,
            keys,
            confirmation: None,
            _tree_events: tree_events,
            _targets: targets,
        };
        if this.backend.source().is_ok() {
            this.list_schemas(cx);
        }
        this
    }

    /// Shows a tile per engine instead of saying that there is nothing to list.
    pub fn offer_engines(&mut self, cx: &mut Context<Self>) {
        self.offers_engines = true;
        cx.notify();
    }

    fn list_schemas(&self, cx: &mut Context<Self>) {
        let schemas = self.backend.schemas();
        cx.spawn(async move |this, cx| {
            let schemas = schemas.await;
            this.update(cx, |this, cx| {
                this.lost = None;
                if let Some(keys) = &this.keys {
                    keys.update(cx, |keys, cx| keys.set_databases(schemas.clone(), cx));
                }
                this.update_model(cx, |model| model.set_schemas(schemas))
            })
        })
        .detach();
    }

    fn expanded(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        self.model.expand(id);
        self.list_expanded(cx);
    }

    /// Asks for what the open nodes hold and was not asked for yet.
    fn list_expanded(&mut self, cx: &mut Context<Self>) {
        for unlisted in self.model.take_unlisted() {
            match unlisted {
                Unlisted::Schema(schema) => self.list_schema(schema, cx),
                Unlisted::Table { schema, table } => self.list_table(schema, table, cx),
            }
        }
    }

    fn list_table(&self, schema: String, table: String, cx: &mut Context<Self>) {
        let details = self.backend.table_details(&schema, &table);
        cx.spawn(async move |this, cx| {
            let details = details.await;
            this.update(cx, |this, cx| {
                this.update_model(cx, |model| model.set_details(&schema, &table, details))
            })
        })
        .detach();
    }

    fn list_schema(&self, schema: String, cx: &mut Context<Self>) {
        let objects = self.backend.schema(&schema);
        cx.spawn(async move |this, cx| {
            let objects = objects.await;
            this.update(cx, |this, cx| {
                this.update_model(cx, |model| model.set_objects(&schema, objects))
            })
        })
        .detach();
    }

    /// Changes what the model lists, and rebuilds the tree and the index from it.
    fn update_model(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut TreeModel)) {
        change(&mut self.model);
        self.index = index(&self.model);
        let selected = self
            .tree
            .read(cx)
            .selected_item()
            .map(|item| item.id.clone());
        self.rebuild_tree(selected, cx);
        self.list_expanded(cx);
        cx.notify();
    }

    /// Replacing the tree's items drops its selection, so it is given again.
    fn rebuild_tree(&mut self, selected: Option<SharedString>, cx: &mut Context<Self>) {
        let items = self.model.items();
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            let ix = selected.and_then(|id| tree.index_of(&id));
            tree.set_selected_index(ix, cx);
        });
    }

    pub fn connection(&self) -> Connection {
        self.lost.unwrap_or_else(|| self.model.connection())
    }

    /// Shows the connection as lost; the tree stays as it was last read.
    pub fn connection_lost(&mut self, cx: &mut Context<Self>) {
        self.lost = Some(Connection::Failed);
        cx.notify();
    }

    /// Lists the schemas again, on a new session.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.lost = Some(Connection::Opening);
        self.backend.reconnect();
        self.list_schemas(cx);
        cx.notify();
    }

    /// What can be searched without asking the server.
    pub fn index(&self) -> &ObjectIndex {
        &self.index
    }

    /// The schemas whose objects are loaded, each with what it holds.
    pub fn listed(&self) -> impl Iterator<Item = (&str, &SchemaObjects)> {
        self.model.listed()
    }

    /// The object selected in the tree; `None` also for a group or a placeholder.
    pub fn selected_node(&self, cx: &App) -> Option<&Node> {
        let item = self.tree.read(cx).selected_item()?;
        self.model.node(&item.id)
    }

    /// Expands the object's schema, which is shown again if it was hidden, and its folder,
    /// selects it and scrolls to it.
    pub fn reveal(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) {
        self.close_filter(cx);
        self.show_schema(&node.schema, cx);
        let Some(id) = self.model.reveal(node) else {
            return;
        };
        self.rebuild_tree(Some(id), cx);
        self.list_expanded(cx);
        self.tree.update(cx, |tree, cx| {
            if let Some(ix) = tree.selected_index() {
                tree.scroll_to_item(ix, ScrollStrategy::Center);
            }
            tree.focus(window, cx);
        });
    }

    /// Opens a table or view in the output dock.
    pub fn open_data(&mut self, node: &Node, cx: &mut Context<Self>) {
        if node.opens() {
            self.output.update(cx, |output, cx| {
                output.open_table(&node.schema, &node.name, cx)
            });
        }
    }

    /// Selects the node at `ix` and opens its data.
    fn open(&mut self, ix: usize, id: &SharedString, cx: &mut Context<Self>) {
        self.tree
            .update(cx, |tree, cx| tree.set_selected_index(Some(ix), cx));
        if let Some(node) = self.model.node(id).cloned() {
            self.open_data(&node, cx);
        }
    }
}

fn index(model: &TreeModel) -> ObjectIndex {
    // One data source until the app has several, so its label tells nothing apart.
    ObjectIndex::new([("", model.listed())])
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl EventEmitter<NewQueryRequested> for ExplorerPanel {}

impl EventEmitter<NewQueryFileRequested> for ExplorerPanel {}

impl EventEmitter<DataSourcesRequested> for ExplorerPanel {}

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
        let engine = self.engine;
        let rows = tree(&self.tree, move |ix, entry, selected, _, cx| {
            let this = this.clone();
            let id = entry.item().id.clone();
            // The explorer is gone only while the window closes.
            let kind = this.read_with(cx, |this, _| this.model.kind(&id));
            let kind = kind.unwrap_or(Kind::Waiting);
            let badge = this
                .upgrade()
                .and_then(|this| schema_chooser::badge(&this, &id, cx));
            let open = kind.opens().then_some(move |cx: &mut App| {
                // The explorer is gone only while the window closes.
                let _ = this.update(cx, |this, cx| this.open(ix, &id, cx));
            });
            row::row(ix, entry, &kind, engine, open, badge, cx).selected(selected)
        })
        .context_menu(move |_, entry, menu, window, cx| {
            let node = panel
                .upgrade()
                .and_then(|panel| panel.read(cx).model.node(&entry.item().id).cloned());
            match node {
                Some(node) => menu::build(menu, &node, &panel, window, cx),
                None => menu,
            }
        })
        .size_full();
        let content = if self.offers_engines {
            self.engine_tiles(cx).into_any_element()
        } else if let Some(keys) = self.keys.clone() {
            v_flex()
                .size_full()
                .child(self.key_tools(cx))
                .child(div().flex_1().min_h_0().child(keys))
                .into_any_element()
        } else {
            v_flex()
                .size_full()
                .child(self.tools(cx))
                .child(div().flex_1().min_h_0().child(rows))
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
            .on_action(cx.listener(|this, _: &shortcuts::EditTable, window, cx| {
                this.run_on_selected(Action::EditTable.id(), window, cx)
            }))
            .child(content)
    }
}
