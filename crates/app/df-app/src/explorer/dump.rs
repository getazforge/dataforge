//! "Dump" of a schema, or of the database that holds the schemas.

use df_core::dump::dump_tools;
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Kind;
use crate::backend::SourceKey;
use crate::dump::{self, DumpOf};

/// The id of the command.
pub const DUMP: &str = "dump";

impl ExplorerPanel {
    /// The source whose database the item `id` stands for, when it can be dumped.
    pub(super) fn database(&self, id: &str) -> Option<SourceKey> {
        let (root, id) = self.located(id)?;
        let dumped = !dump_tools(root.backend.engine()).is_empty();
        (dumped && root.model.kind(&id) == Kind::Database).then(|| root.backend.key())
    }

    /// [`Self::database`] of the selected item.
    pub fn selected_database(&self, cx: &App) -> Option<SourceKey> {
        self.database(&self.tree.read(cx).selected_item()?.id)
    }

    /// Asks how to dump `schema`, or the whole database.
    pub fn dump(
        &self,
        source: SourceKey,
        schema: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(root) = self.root(source) else {
            return;
        };
        let mut schemas: Vec<String> = root.model.schema_names().map(str::to_owned).collect();
        // A bookmarked one can be dumped before its source has listed any.
        schemas.extend(schema.clone().filter(|schema| !schemas.contains(schema)));
        let of = DumpOf {
            source: root.backend.clone(),
            schemas,
            schema,
        };
        dump::open(of, self.output.clone(), window, cx);
    }
}
