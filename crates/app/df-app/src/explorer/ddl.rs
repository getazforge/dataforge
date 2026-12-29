//! Generate DDL: asks for an object's script and hands on the answer.

use df_core::ObjectKind;
use df_sql::quote;
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::{Backend, DdlRequest};

#[cfg(test)]
mod tests;

/// A script to open in a console: the server's answer to Generate DDL, or the start of a
/// new object.
pub struct DdlAnswered {
    /// The source it is for.
    pub source: Backend,
    /// The object's own name.
    pub name: String,
    /// The object's name with its schema, quoted where it has to be.
    pub qualified_name: String,
    /// The script, or why there is none.
    pub script: Result<String, String>,
}

/// What to ask for; `None` for an object with no DDL yet.
pub(super) fn request(node: &Node) -> Option<DdlRequest> {
    let (schema, name) = (node.schema.clone(), node.name.clone());
    match node.kind {
        ObjectKind::Table => Some(DdlRequest::Table {
            target_schema: schema.clone(),
            schema,
            table: name,
        }),
        ObjectKind::View | ObjectKind::MaterializedView => Some(DdlRequest::View { schema, name }),
        ObjectKind::Schema => Some(DdlRequest::Schema { schema }),
        ObjectKind::Partition { .. } | ObjectKind::Routine => None,
    }
}

impl ExplorerPanel {
    pub(super) fn generate_ddl(&self, node: &Node, cx: &mut Context<Self>) {
        let (Some(request), Some(source)) = (request(node), self.backend_of(node)) else {
            return;
        };
        let source = source.clone();
        let name = node.name.clone();
        let qualified_name = match node.kind {
            ObjectKind::Schema => quote::ident(&node.name).into_owned(),
            _ => quote::qualified(&node.schema, &node.name),
        };
        let script = source.generate_ddl(source.engine(), request);
        cx.spawn(async move |this, cx| {
            let script = script.await;
            this.update(cx, |_, cx| {
                cx.emit(DdlAnswered {
                    source,
                    name,
                    qualified_name,
                    script,
                })
            })
        })
        .detach();
    }
}
