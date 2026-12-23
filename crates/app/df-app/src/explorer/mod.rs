mod model;

use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{TreeEvent, TreeState, tree};
use gpui_kit::*;

use crate::backend::Backend;
use crate::output::OutputPanel;
use model::TreeModel;

/// The database explorer: the schemas, and each one's objects, through the core.
pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    tree: Entity<TreeState>,
    backend: Backend,
    output: Entity<OutputPanel>,
    model: TreeModel,
    _tree_events: Subscription,
}

impl ExplorerPanel {
    /// Lists the schemas now; a schema's objects when it is expanded. Clicking a
    /// table or view opens it in the output dock.
    pub fn new(backend: Backend, output: Entity<OutputPanel>, cx: &mut Context<Self>) -> Self {
        let mut model = TreeModel::default();
        let tree = cx.new(|cx| TreeState::new(cx).items(model.items()));
        let tree_events = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| match event {
            TreeEvent::Expanded(id) => this.expanded(id, cx),
            TreeEvent::Collapsed(id) => this.model.collapse(id),
        });
        let schemas = backend.schemas();
        cx.spawn(async move |this, cx| {
            let schemas = schemas.await;
            this.update(cx, |this, cx| {
                this.update_model(cx, |model| model.set_schemas(schemas))
            })
        })
        .detach();
        Self {
            focus_handle: cx.focus_handle(),
            tree,
            backend,
            output,
            model,
            _tree_events: tree_events,
        }
    }

    fn expanded(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        let Some(schema) = self.model.expand(id) else {
            return;
        };
        let objects = self.backend.schema(&schema);
        cx.spawn(async move |this, cx| {
            let objects = objects.await;
            this.update(cx, |this, cx| {
                this.update_model(cx, |model| model.set_objects(&schema, objects))
            })
        })
        .detach();
    }

    /// Changes the model and rebuilds the tree from it.
    fn update_model(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut TreeModel)) {
        change(&mut self.model);
        let items = self.model.items();
        self.tree.update(cx, |tree, cx| tree.set_items(items, cx));
    }

    fn open(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        if let Some(node) = self.model.node(id).filter(|node| node.opens()) {
            self.output.update(cx, |output, cx| {
                output.open_table(&node.schema, &node.name, cx)
            });
        }
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}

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
        "Explorer"
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let rows = tree(&self.tree, move |ix, entry, selected, _, _| {
            let this = this.clone();
            let id = entry.item().id.clone();
            ListItem::new(ix)
                .selected(selected)
                .pl(px(14.) * entry.depth() + px(8.))
                .child(entry.item().label.clone())
                .on_click(move |_, _, cx| {
                    // The explorer is gone only while the window closes.
                    let _ = this.update(cx, |this, cx| this.open(&id, cx));
                })
        })
        .size_full();
        div().id("explorer").test_support().size_full().child(rows)
    }
}
