//! "New table", "Edit table" and what a table's "+" adds ask for a designer tab.

use df_core::Part;
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::Backend;
use crate::table_designer::Target;

/// A table of this schema of the source is to be designed.
pub struct DesignerRequested {
    pub backend: Backend,
    pub schema: String,
    pub target: Target,
}

impl EventEmitter<DesignerRequested> for ExplorerPanel {}

impl ExplorerPanel {
    pub(super) fn new_table(&mut self, node: &Node, backend: Backend, cx: &mut Context<Self>) {
        let schema = node.schema.clone();
        cx.emit(DesignerRequested {
            backend,
            schema,
            target: Target::New,
        });
    }

    /// Opens the table of `node` in the designer, with a part of that kind to fill in.
    pub(super) fn edit_table(
        &mut self,
        node: &Node,
        backend: Backend,
        add: Option<Part>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(DesignerRequested {
            backend,
            schema: node.schema.clone(),
            target: Target::Table {
                name: node.name.clone(),
                add,
            },
        });
    }
}
