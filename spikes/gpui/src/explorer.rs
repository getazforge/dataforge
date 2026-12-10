use std::time::{Duration, Instant};

use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{TreeItem, TreeState, tree};
use gpui_kit::*;

const SCHEMAS: usize = 10;
const TABLES_PER_SCHEMA: usize = 10_000;

/// Database explorer stand-in: 10 schemas of 10 000 tables, all expanded.
pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    pub tree: Entity<TreeState>,
    pub build_time: Duration,
}

impl ExplorerPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let started = Instant::now();
        let items: Vec<TreeItem> = (0..SCHEMAS)
            .map(|schema| {
                let tables = (0..TABLES_PER_SCHEMA).map(|table| {
                    TreeItem::new(
                        format!("s{schema}.t{table}"),
                        format!("table_{table:05}"),
                    )
                });
                TreeItem::new(format!("s{schema}"), format!("schema_{schema:02}"))
                    .expanded(true)
                    .children(tables.collect::<Vec<_>>())
            })
            .collect();
        let tree = cx.new(|cx| TreeState::new(cx).items(items));
        Self {
            focus_handle: cx.focus_handle(),
            tree,
            build_time: started.elapsed(),
        }
    }

    pub fn node_count() -> usize {
        SCHEMAS * (TABLES_PER_SCHEMA + 1)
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
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tree(&self.tree, |ix, entry, selected, _, _| {
            ListItem::new(ix)
                .selected(selected)
                .pl(px(14.) * entry.depth() + px(8.))
                .child(entry.item().label.clone())
        })
        .size_full()
    }
}
