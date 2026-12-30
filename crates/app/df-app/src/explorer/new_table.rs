//! "New table" on a schema asks for a designer tab on it.

use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::Backend;

/// A new table is to be designed in this schema of the source.
pub struct NewTableRequested {
    pub backend: Backend,
    pub schema: String,
}

impl EventEmitter<NewTableRequested> for ExplorerPanel {}

impl ExplorerPanel {
    pub(super) fn new_table(&mut self, node: &Node, backend: Backend, cx: &mut Context<Self>) {
        let schema = node.schema.clone();
        cx.emit(NewTableRequested { backend, schema });
    }
}
