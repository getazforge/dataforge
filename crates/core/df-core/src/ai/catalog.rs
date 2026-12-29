//! What a data source holds, as the drivers' catalog readers tell it.

use df_driver_api::{RoutineKind, SchemaObjects, Session, TableDetails};
use serde::Serialize;

use super::limits::fitting;
use super::read::within;
use super::{AiError, Assistant};

const DEFAULT_PAGE: usize = 100;
const MAX_PAGE: usize = 500;
const CATALOG_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Which objects of a data source to list.
#[derive(Clone, Debug, Default)]
pub struct ObjectFilter {
    /// Without one, the schemas are listed.
    pub schema: Option<String>,
    /// `table`, `view`, `materialized_view`, `function` or `procedure`.
    pub kind: Option<String>,
    pub offset: usize,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub kind: &'static str,
    pub name: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    pub items: Vec<Entry>,
    pub total: usize,
    /// Where the next page starts; `None` on the last.
    pub next_offset: Option<usize>,
}

/// A table or a view.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Description {
    pub columns: Vec<Column>,
    /// The primary key and the unique constraints.
    pub keys: Vec<Key>,
    pub foreign_keys: Vec<ForeignKey>,
    pub indexes: Vec<Index>,
    /// Some of the above did not fit the answer.
    pub cut: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub nullable: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub enum_labels: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Key {
    pub name: String,
    pub columns: Vec<String>,
    pub primary: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_schema: String,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Index {
    pub name: String,
    pub unique: bool,
}

impl Assistant {
    /// A page of the schemas of the data source `name`, or of the objects of one.
    pub async fn objects(&self, name: &str, filter: ObjectFilter) -> Result<Page, AiError> {
        let mut session = self.open(&self.shared(name)?).await?;
        let (canceller, closer) = (session.canceller(), session.closer());
        let work = entries(session.as_mut(), filter.schema.as_deref());
        let found = within(CATALOG_TIMEOUT, canceller, work).await;
        closer.close().await;
        let mut found = found?;
        if let Some(kind) = &filter.kind {
            found.retain(|entry| entry.kind == kind);
        }
        Ok(page(found, filter.offset, filter.limit))
    }

    /// The columns, keys and indexes of a table or a view.
    pub async fn describe(
        &self,
        name: &str,
        schema: &str,
        table: &str,
    ) -> Result<Description, AiError> {
        let mut session = self.open(&self.shared(name)?).await?;
        let (canceller, closer) = (session.canceller(), session.closer());
        let work = async { Ok(session.describe_table(schema, table).await?) };
        let details = within(CATALOG_TIMEOUT, canceller, work).await;
        closer.close().await;
        let details = details?;
        if details.columns.is_empty() {
            return Err(AiError::Refused("there is no such table or view"));
        }
        Ok(description(details))
    }
}

async fn entries(session: &mut dyn Session, schema: Option<&str>) -> Result<Vec<Entry>, AiError> {
    match schema {
        None => {
            let schemas = session.list_schemas().await?;
            Ok(schemas
                .into_iter()
                .map(|name| Entry {
                    kind: "schema",
                    name,
                })
                .collect())
        }
        Some(schema) => Ok(objects_of(session.list_schema(schema).await?)),
    }
}

fn objects_of(objects: SchemaObjects) -> Vec<Entry> {
    let entry = |kind| move |name| Entry { kind, name };
    let tables = objects.tables.into_iter().map(|table| table.name);
    let routines = objects.routines.into_iter().map(|routine| {
        let kind = match routine.kind {
            RoutineKind::Function => "function",
            RoutineKind::Procedure => "procedure",
        };
        let name = if routine.arguments.is_empty() {
            routine.name
        } else {
            format!("{}({})", routine.name, routine.arguments)
        };
        Entry { kind, name }
    });
    tables
        .map(entry("table"))
        .chain(objects.views.into_iter().map(entry("view")))
        .chain(
            objects
                .materialized_views
                .into_iter()
                .map(entry("materialized_view")),
        )
        .chain(routines)
        .collect()
}

fn page(found: Vec<Entry>, offset: usize, limit: Option<usize>) -> Page {
    let total = found.len();
    let limit = limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let wanted = found.into_iter().skip(offset).take(limit).collect();
    let (items, _) = fitting(wanted, &mut 0);
    let end = offset.saturating_add(items.len());
    Page {
        next_offset: (!items.is_empty() && end < total).then_some(end),
        items,
        total,
    }
}

fn description(details: TableDetails) -> Description {
    let used = &mut 0;
    let columns = details.columns.into_iter().map(|c| Column {
        name: c.name,
        type_name: c.type_name,
        nullable: c.nullable,
        enum_labels: c.enum_labels,
    });
    let keys = details.keys.into_iter().map(|k| Key {
        name: k.name,
        columns: k.columns,
        primary: k.primary,
    });
    let foreign_keys = details.foreign_keys.into_iter().map(|f| ForeignKey {
        name: f.name,
        columns: f.columns,
        referenced_schema: f.referenced_schema,
        referenced_table: f.referenced_table,
        referenced_columns: f.referenced_columns,
    });
    let indexes = details.indexes.into_iter().map(|i| Index {
        name: i.name,
        unique: i.unique,
    });
    let (columns, columns_cut) = fitting(columns.collect(), used);
    let (keys, keys_cut) = fitting(keys.collect(), used);
    let (foreign_keys, foreign_keys_cut) = fitting(foreign_keys.collect(), used);
    let (indexes, indexes_cut) = fitting(indexes.collect(), used);
    Description {
        columns,
        keys,
        foreign_keys,
        indexes,
        cut: columns_cut || keys_cut || foreign_keys_cut || indexes_cut,
    }
}
