//! The database tree's model. Schemas and their objects are listed by name only; a
//! table's columns, keys and indexes load when it is expanded, and stay cached until
//! the schema is refreshed. There are no introspection levels to configure (EXP-008).

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use df_driver_api::{
    IndexDefinition, SchemaObjects, Session, TableDefinition, TableDetails, ViewDefinition,
};
use df_sql::ddl;
use df_sql::quote::qualified;

use crate::CoreError;

#[derive(Debug)]
pub struct Explorer {
    session: Box<dyn Session>,
    schemas: HashMap<String, SchemaNode>,
    /// The names the last [`Self::schemas`] call returned.
    names: Option<Vec<String>>,
    system_schemas: bool,
}

#[derive(Debug)]
struct SchemaNode {
    objects: SchemaObjects,
    tables: HashMap<String, TableDetails>,
}

impl Explorer {
    /// `session` should be dedicated to metadata, separate from query tabs.
    pub fn new(session: Box<dyn Session>) -> Self {
        Self {
            session,
            schemas: HashMap::new(),
            names: None,
            system_schemas: false,
        }
    }

    /// Whether the top level also lists the server's system schemas; off by default.
    pub fn show_system_schemas(&mut self, show: bool) {
        self.system_schemas = show;
        self.names = None;
    }

    /// The tree's top level, read from the server on every call so it is always current.
    pub async fn schemas(&mut self) -> Result<Vec<String>, CoreError> {
        let mut names = self.session.list_schemas().await?;
        if self.system_schemas {
            names.extend(self.session.list_system_schemas().await?);
        }
        self.names = Some(names.clone());
        Ok(names)
    }

    /// The schema names as last listed, so completion does not ask on every keystroke.
    pub async fn cached_schemas(&mut self) -> Result<Vec<String>, CoreError> {
        match &self.names {
            Some(names) => Ok(names.clone()),
            None => self.schemas().await,
        }
    }

    /// The schema's objects, loaded on first use.
    pub async fn schema(&mut self, schema: &str) -> Result<&SchemaObjects, CoreError> {
        let node = load_schema(&mut self.schemas, self.session.as_mut(), schema).await?;
        Ok(&node.objects)
    }

    /// The schemas whose objects are loaded, in no particular order.
    pub fn listed(&self) -> impl Iterator<Item = (&str, &SchemaObjects)> {
        self.schemas
            .iter()
            .map(|(name, node)| (name.as_str(), &node.objects))
    }

    /// Columns, keys and indexes of a table, loaded when the table is first expanded.
    pub async fn table(&mut self, schema: &str, table: &str) -> Result<&TableDetails, CoreError> {
        let node = load_schema(&mut self.schemas, self.session.as_mut(), schema).await?;
        match node.tables.entry(table.to_owned()) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                Ok(entry.insert(self.session.describe_table(schema, table).await?))
            }
        }
    }

    /// An index's definition. Like the other definitions to edit, it is read from the
    /// server on every call, so an edit never starts from a stale one.
    pub async fn index(&mut self, schema: &str, index: &str) -> Result<IndexDefinition, CoreError> {
        let found = self.session.describe_index(schema, index).await?;
        found.ok_or_else(|| CoreError::ObjectNotFound(format!("index {schema}.{index}")))
    }

    /// The definition of a table or a view, which has its comments.
    pub async fn definition(
        &mut self,
        schema: &str,
        name: &str,
    ) -> Result<TableDefinition, CoreError> {
        let found = self.session.table_definition(schema, name).await?;
        found.ok_or_else(|| CoreError::TableNotFound(format!("{schema}.{name}")))
    }

    /// The name and definition of every table of the schema, without its views.
    pub async fn definitions(
        &mut self,
        schema: &str,
    ) -> Result<Vec<(String, TableDefinition)>, CoreError> {
        Ok(self.session.table_definitions(schema).await?)
    }

    pub async fn view(&mut self, schema: &str, view: &str) -> Result<ViewDefinition, CoreError> {
        let found = self.session.describe_view(schema, view).await?;
        found.ok_or_else(|| CoreError::ObjectNotFound(format!("view {schema}.{view}")))
    }

    /// The `create or replace` statement of a function or procedure, to edit.
    pub async fn routine_source(&mut self, signature: &str) -> Result<String, CoreError> {
        let source = self.session.routine_source(signature).await?;
        Ok(ddl::lowercase_keywords(&source))
    }

    /// The types `schema` declares, as a column of another schema names them. Read each
    /// time: nothing else lists them.
    pub async fn types(&mut self, schema: &str) -> Result<Vec<String>, CoreError> {
        let types = self.session.type_definitions(schema).await?;
        Ok(types
            .into_iter()
            .map(|found| qualified(schema, &found.name))
            .collect())
    }

    /// Drops everything cached for the schema and lists it again, picking up changes
    /// made by other clients.
    pub async fn refresh(&mut self, schema: &str) -> Result<&SchemaObjects, CoreError> {
        self.schemas.remove(schema);
        self.schema(schema).await
    }

    /// Statements sent since the last call.
    pub fn take_sent(&mut self) -> Vec<String> {
        self.session.take_sent()
    }
}

async fn load_schema<'a>(
    schemas: &'a mut HashMap<String, SchemaNode>,
    session: &mut dyn Session,
    schema: &str,
) -> Result<&'a mut SchemaNode, CoreError> {
    match schemas.entry(schema.to_owned()) {
        Entry::Occupied(entry) => Ok(entry.into_mut()),
        Entry::Vacant(entry) => {
            let objects = session.list_schema(schema).await?;
            Ok(entry.insert(SchemaNode {
                objects,
                tables: HashMap::new(),
            }))
        }
    }
}

#[cfg(test)]
mod tests;
