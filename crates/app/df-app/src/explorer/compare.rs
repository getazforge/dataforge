//! "Compare structure" of a schema: with the other one selected, or with one to choose.
//! The tree selects one row, so the second schema is kept beside its selection.

use df_core::ObjectKind;
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::Backend;
use crate::structure_compare::pick_target;

/// Two schemas of a source are to be compared.
#[derive(Clone)]
pub struct CompareRequested {
    pub backend: Backend,
    pub origin: String,
    pub target: String,
}

impl EventEmitter<CompareRequested> for ExplorerPanel {}

/// The schema selected in the tree and the one selected after it.
pub(super) struct Pair {
    first: Node,
    second: Node,
}

impl ExplorerPanel {
    /// Selects the schema at `ix` beside the one selected already, or no longer.
    pub(super) fn select_beside(&mut self, ix: usize, id: &SharedString, cx: &mut Context<Self>) {
        let Some(second) = self.node(id).cloned() else {
            return;
        };
        let first = self.selected_node(cx).cloned();
        let first =
            first.filter(|first| first.kind == ObjectKind::Schema && first.source == second.source);
        match first {
            Some(first) if first != second => {
                let chosen = self.is_paired(&second);
                self.pair = (!chosen).then_some(Pair { first, second });
            }
            Some(_) => {}
            None => self
                .tree
                .update(cx, |tree, cx| tree.set_selected_index(Some(ix), cx)),
        }
        cx.notify();
    }

    /// Whether the node is the schema selected beside the tree's own selection.
    pub(super) fn is_paired(&self, node: &Node) -> bool {
        self.pair.as_ref().is_some_and(|pair| pair.second == *node)
    }

    /// The pair lasts as long as its first schema is selected.
    pub(super) fn check_pair(&mut self, cx: &App) {
        let selected = self.selected_node(cx);
        if self.pair.as_ref().map(|pair| &pair.first) != selected {
            self.pair = None;
        }
    }

    /// The schemas `node` can be compared with.
    pub(super) fn other_schemas(&self, node: &Node) -> Vec<String> {
        let names = self.root(node.source).map(|root| root.model.schema_names());
        let names = names.into_iter().flatten();
        names
            .filter(|name| *name != node.name)
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn compare_structure(
        &mut self,
        node: &Node,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pair = self.pair.as_ref();
        if let Some(pair) = pair.filter(|pair| pair.first == *node || pair.second == *node) {
            return cx.emit(CompareRequested {
                backend,
                origin: pair.first.name.clone(),
                target: pair.second.name.clone(),
            });
        }
        let (explorer, origin) = (cx.weak_entity(), node.name.clone());
        let picked = move |target, cx: &mut App| {
            let requested = CompareRequested {
                backend: backend.clone(),
                origin: origin.clone(),
                target,
            };
            // The explorer is gone only while the window closes.
            let _ = explorer.update(cx, |_, cx| cx.emit(requested));
        };
        pick_target(
            node.name.clone(),
            self.other_schemas(node),
            picked,
            window,
            cx,
        );
    }
}
