//! Opening a source's connection, and telling when an open one is lost.

use gpui_kit::*;

use super::super::model::SOURCE;
use super::super::{Connection, ExplorerPanel};
use crate::backend::SourceKey;
use crate::notifications::{Level, Notice, notify};

impl ExplorerPanel {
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
    pub(super) fn lost(&mut self, key: SourceKey, cx: &mut Context<Self>) {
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
}
