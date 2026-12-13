mod live;
mod synthetic;

use std::time::{Duration, Instant};

use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{TreeEvent, TreeState, tree};
use gpui_kit::*;

use crate::backend::Backend;
use crate::grid::GridPanel;
use live::LiveTree;

/// The database explorer: the real database through the core, or a synthetic tree
/// of 100 010 nodes for the benchmarks.
pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    pub tree: Entity<TreeState>,
    pub build_time: Duration,
    live: Option<Live>,
}

struct Live {
    backend: Backend,
    grid: Entity<GridPanel>,
    model: LiveTree,
    _tree_events: Subscription,
}

impl ExplorerPanel {
    pub fn synthetic(cx: &mut Context<Self>) -> Self {
        let started = Instant::now();
        let tree = cx.new(|cx| TreeState::new(cx).items(synthetic::items()));
        Self {
            focus_handle: cx.focus_handle(),
            tree,
            build_time: started.elapsed(),
            live: None,
        }
    }

    /// Lists the schemas now; a schema's objects when it is expanded. Clicking a
    /// table or view opens it in `grid`.
    pub fn live(backend: Backend, grid: Entity<GridPanel>, cx: &mut Context<Self>) -> Self {
        let mut model = LiveTree::default();
        let tree = cx.new(|cx| TreeState::new(cx).items(model.items()));
        let tree_events = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| match event {
            TreeEvent::Expanded(id) => this.expanded(id, cx),
            TreeEvent::Collapsed(id) => {
                if let Some(live) = &mut this.live {
                    live.model.collapse(id);
                }
            }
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
            build_time: Duration::ZERO,
            live: Some(Live {
                backend,
                grid,
                model,
                _tree_events: tree_events,
            }),
        }
    }

    pub fn node_count() -> usize {
        synthetic::NODES
    }

    pub fn schema_names(&self) -> Vec<String> {
        let names = self.live.as_ref().map(|live| live.model.schema_names());
        names
            .unwrap_or_default()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    pub fn is_listed(&self, schema: &str) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.model.is_listed(schema))
    }

    /// Expands a schema as a click on it would.
    pub fn expand_schema(&mut self, schema: &str, cx: &mut Context<Self>) {
        self.expanded(&LiveTree::schema_id(schema), cx);
        self.update_model(cx, |_| {});
    }

    fn expanded(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        let Some(live) = &mut self.live else {
            return;
        };
        let Some(schema) = live.model.expand(id) else {
            return;
        };
        let objects = live.backend.schema(&schema);
        cx.spawn(async move |this, cx| {
            let objects = objects.await;
            this.update(cx, |this, cx| {
                this.update_model(cx, |model| model.set_objects(&schema, objects))
            })
        })
        .detach();
    }

    /// Changes the live model and rebuilds the tree from it.
    fn update_model(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut LiveTree)) {
        let Some(live) = &mut self.live else {
            return;
        };
        change(&mut live.model);
        let items = live.model.items();
        self.tree.update(cx, |tree, cx| tree.set_items(items, cx));
    }

    fn open(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        let Some(live) = &self.live else {
            return;
        };
        if let Some((schema, table)) = live.model.openable(id) {
            live.grid
                .update(cx, |grid, cx| grid.open_table(schema, table, cx));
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
        tree(&self.tree, move |ix, entry, selected, _, _| {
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
        .size_full()
    }
}
