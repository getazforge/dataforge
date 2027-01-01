//! Showing an object in the tree, wherever it is.

use gpui_kit::*;

use super::{ExplorerPanel, Node, model, roots};
use crate::backend::SourceKey;

impl ExplorerPanel {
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
    pub(super) fn reveal_listed(
        &mut self,
        node: Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reveal(&node, window, cx) {
            return;
        }
        let schema = model::schema_id(&node.schema);
        self.touch(node.source, cx);
        self.update_model(node.source, cx, |model| model.expand(&schema));
        self.awaited = Some(node);
    }

    pub(super) fn reveal_awaited(&mut self, key: SourceKey, schema: &str, cx: &mut Context<Self>) {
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

    /// Gives the focus to the tree, or to the panel while there is no tree in it.
    pub fn take_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sources.read(cx).nothing_saved() {
            self.focus_handle.focus(window, cx);
        } else {
            self.focus_selected(window, cx);
        }
    }

    fn scroll_to_selected(&self, cx: &mut Context<Self>) {
        self.tree.update(cx, |tree, _| {
            if let Some(ix) = tree.selected_index() {
                tree.scroll_to_item(ix, ScrollStrategy::Center);
            }
        });
    }

    pub(super) fn focus_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_selected(cx);
        self.tree.update(cx, |tree, cx| tree.focus(window, cx));
    }
}
