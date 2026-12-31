//! What the server has that a design can name: the types of the schema, its schemas,
//! their tables and the columns of a table. Each is read once, when a form first needs
//! it; until it answers, or if it cannot, nothing is offered.

use std::collections::HashMap;
use std::future::Future;

use df_driver_api::Engine;
use gpui_kit::*;

use super::TableDesigner;

#[derive(Default)]
pub(super) struct Catalog {
    pub types: Vec<SharedString>,
    pub schemas: Vec<SharedString>,
    /// By schema. An entry that is empty may still be on its way.
    pub tables: HashMap<String, Vec<SharedString>>,
    /// By schema and table.
    pub columns: HashMap<(String, String), Vec<String>>,
}

fn shared(names: Vec<String>) -> Vec<SharedString> {
    names.into_iter().map(SharedString::from).collect()
}

impl TableDesigner {
    /// Reads what every form of the engine may need.
    pub(super) fn load_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.catalog.types = df_core::column_types(self.engine)
            .into_iter()
            .map(SharedString::from)
            .collect();
        if self.engine == Engine::Postgres {
            let types = self.backend.types(&self.draft.schema);
            self.answered(types, window, cx, |catalog, types| {
                catalog.types.extend(shared(types));
            });
        }
        // A SQLite foreign key stays in the table's schema.
        if self.engine != Engine::Sqlite {
            let schemas = self.backend.schemas();
            self.answered(schemas, window, cx, |catalog, schemas| {
                catalog.schemas = shared(schemas);
            });
        }
    }

    pub(super) fn load_tables(
        &mut self,
        schema: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Not every prefix of a name being typed: only a schema that there is.
        let listed =
            schema == self.draft.schema || self.catalog.schemas.iter().any(|name| *name == schema);
        if !listed || self.catalog.tables.contains_key(schema) {
            return;
        }
        let schema = schema.to_owned();
        self.catalog.tables.insert(schema.clone(), Vec::new());
        let objects = self.backend.schema(&schema);
        self.answered(objects, window, cx, |catalog, objects| {
            let names = objects.tables.into_iter().map(|table| table.name);
            catalog
                .tables
                .insert(schema, names.map(SharedString::from).collect());
        });
    }

    /// The columns of the table the foreign key `at` points to, once it is listed.
    pub(super) fn load_columns(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.draft.foreign_keys.get(at) else {
            return;
        };
        let table = (key.ref_schema.clone(), key.ref_table.clone());
        let listed = self
            .catalog
            .tables
            .get(&table.0)
            .is_some_and(|tables| tables.iter().any(|name| *name == table.1));
        if !listed || self.catalog.columns.contains_key(&table) {
            return;
        }
        self.catalog.columns.insert(table.clone(), Vec::new());
        let details = self.backend.table_details(&table.0, &table.1);
        self.answered(details, window, cx, |catalog, details| {
            let columns = details.columns.into_iter().map(|column| column.name);
            catalog.columns.insert(table, columns.collect());
        });
    }

    /// Keeps the answer of the server and offers it in the form on screen.
    fn answered<T: 'static>(
        &mut self,
        answer: impl Future<Output = Result<T, String>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        keep: impl FnOnce(&mut Catalog, T) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else {
                return;
            };
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                keep(&mut this.catalog, answer);
                this.offer(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
