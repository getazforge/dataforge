//! What each source is asked to list: what the open nodes hold, then the schemas nobody
//! has expanded, for the searches.

use std::sync::Arc;

use df_core::ObjectIndex;
use df_driver_api::SchemaObjects;
use gpui_kit::*;

use super::model::Unlisted;
use super::{Connection, ExplorerPanel};
use crate::backend::SourceKey;

impl ExplorerPanel {
    /// Asks for what the open nodes hold and was not asked for yet.
    pub(super) fn list_expanded(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        let Some(root) = self.root_mut(key) else {
            return;
        };
        for unlisted in root.model.take_unlisted() {
            match unlisted {
                Unlisted::Schema(schema) => self.list_schema(key, schema, cx),
                Unlisted::Table { schema, table } => self.list_table(key, schema, table, cx),
            }
        }
    }

    fn list_table(
        &mut self,
        key: SourceKey,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root(key) else {
            return;
        };
        let details = root.backend.table_details(&schema, &table);
        let generation = root.generation;
        cx.spawn(async move |this, cx| {
            let details = details.await;
            this.update(cx, |this, cx| {
                if let Some(root) = this.asked(key, generation) {
                    root.model.set_details(&schema, &table, details);
                    this.refresh_tree(cx);
                }
            })
        })
        .detach();
    }

    pub(super) fn list_schema(&mut self, key: SourceKey, schema: String, cx: &mut Context<Self>) {
        let Some(root) = self.root(key) else {
            return;
        };
        let (objects, generation) = (root.backend.schema(&schema), root.generation);
        cx.spawn(async move |this, cx| {
            let objects = objects.await;
            this.update(cx, |this, cx| {
                this.take_objects(key, generation, &schema, objects, cx);
            })
        })
        .detach();
    }

    fn take_objects(
        &mut self,
        key: SourceKey,
        generation: u64,
        schema: &str,
        objects: Result<SchemaObjects, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.asked(key, generation) else {
            return;
        };
        root.model.set_objects(schema, objects.map(Arc::new));
        // The tree is the same while the schema is closed.
        if root.model.shows_objects(schema) {
            self.refresh_tree(cx);
        }
        self.index_objects(cx);
    }

    /// Lists the schemas shown that nobody has expanded, for the searches. One at a time,
    /// so that what the user asks for waits for one at most.
    pub(super) fn list_in_background(&mut self, key: SourceKey, cx: &mut Context<Self>) {
        let Some(root) = self.root_mut(key) else {
            return;
        };
        if root.keys.is_some() || std::mem::replace(&mut root.listing, true) {
            return;
        }
        let generation = root.generation;
        cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, _| this.next_schema(key, generation));
                let Ok(Some((schema, objects))) = next else {
                    return;
                };
                let objects = objects.await;
                // The explorer is gone only with its project.
                let _ = this.update(cx, |this, cx| {
                    this.take_objects(key, generation, &schema, objects, cx);
                });
            }
        })
        .detach();
    }

    /// Asks for the next schema to list in the background.
    fn next_schema(
        &mut self,
        key: SourceKey,
        generation: u64,
    ) -> Option<(
        String,
        impl Future<Output = Result<SchemaObjects, String>> + use<>,
    )> {
        let root = self.asked(key, generation)?;
        let open = root.connection == Connection::Open;
        let next = open.then(|| root.model.take_unasked()).flatten();
        root.listing = next.is_some();
        let schema = next?;
        let objects = root.backend.schema(&schema);
        Some((schema, objects))
    }

    /// Prepares the search of the objects listed, off the UI thread: a server may have
    /// many thousands. One listed meanwhile has it done again.
    pub(super) fn index_objects(&mut self, cx: &mut Context<Self>) {
        self.index_stale = true;
        if std::mem::replace(&mut self.indexing, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let listed = this.update(cx, |this, _| {
                    let stale = std::mem::take(&mut this.index_stale);
                    this.indexing = stale;
                    stale.then(|| this.all_listed())
                });
                let Ok(Some(listed)) = listed else {
                    return;
                };
                let index = cx.background_spawn(async move { index(&listed) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.index = index;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn all_listed(&self) -> Listed {
        let roots = self.roots.iter();
        roots
            .map(|root| {
                let schemas = root.model.listed();
                let schemas = schemas.map(|(name, objects)| (name.to_owned(), objects.clone()));
                (root.backend.key().to_string(), schemas.collect())
            })
            .collect()
    }
}

/// Of each source, by its key, the schemas whose objects are listed.
type Listed = Vec<(String, Vec<(String, Arc<SchemaObjects>)>)>;

fn index(listed: &Listed) -> ObjectIndex {
    ObjectIndex::new(listed.iter().map(|(source, schemas)| {
        let schemas = schemas.iter();
        let schemas = schemas.map(|(name, objects)| (name.as_str(), objects.as_ref()));
        (source.as_str(), schemas)
    }))
}
