//! What a data source holds, as the drivers' catalog readers tell it.

use df_driver_api::{RoutineEntry, RoutineKind, SchemaObjects, Session, TableDetails};
use serde::Serialize;

use super::limits::fitting;
use super::read::Bounds;
use super::{AiError, Assistant};

const DEFAULT_PAGE: usize = 100;
const MAX_PAGE: usize = 500;
pub(super) const CATALOG_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Which objects of a data source to list.
#[derive(Clone, Debug, Default)]
pub struct ObjectFilter {
    /// Without one, the schemas are listed, or all of them searched.
    pub schema: Option<String>,
    /// `table`, `view`, `materialized_view`, `function` or `procedure`.
    pub kind: Option<String>,
    pub offset: usize,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// Said by a search only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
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
        let bounds = Bounds::of(session.as_ref(), CATALOG_TIMEOUT);
        let work = entries(session.as_mut(), filter.schema.as_deref());
        let found = bounds.run(work).await?;
        Ok(page(found, &filter))
    }

    /// A page of the objects of the data source `name` whose own name holds `pattern`, in
    /// any case. A `*` in it stands for any text.
    pub async fn search(
        &self,
        name: &str,
        pattern: &str,
        filter: ObjectFilter,
    ) -> Result<Page, AiError> {
        let mut session = self.open(&self.shared(name)?).await?;
        let bounds = Bounds::of(session.as_ref(), CATALOG_TIMEOUT);
        let work = matching(session.as_mut(), pattern, filter.schema.as_deref());
        let found = bounds.run(work).await?;
        Ok(page(found, &filter))
    }

    /// The columns, keys and indexes of a table or a view.
    pub async fn describe(
        &self,
        name: &str,
        schema: &str,
        table: &str,
    ) -> Result<Description, AiError> {
        let mut session = self.open(&self.shared(name)?).await?;
        let bounds = Bounds::of(session.as_ref(), CATALOG_TIMEOUT);
        let work = async { Ok(session.describe_table(schema, table).await?) };
        let details = bounds.run(work).await?;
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
                    schema: None,
                    kind: "schema",
                    name,
                })
                .collect())
        }
        Some(schema) => Ok(objects_of(session.list_schema(schema).await?)),
    }
}

/// The objects of `schema`, or of every schema, whose name holds `pattern`.
async fn matching(
    session: &mut dyn Session,
    pattern: &str,
    schema: Option<&str>,
) -> Result<Vec<Entry>, AiError> {
    let schemas = match schema {
        Some(schema) => vec![schema.to_owned()],
        None => session.list_schemas().await?,
    };
    let pattern = pattern.to_lowercase();
    let mut found = Vec::new();
    for schema in schemas {
        let mut objects = session.list_schema(&schema).await?;
        objects.tables.retain(|table| holds(&table.name, &pattern));
        objects.views.retain(|name| holds(name, &pattern));
        objects
            .materialized_views
            .retain(|name| holds(name, &pattern));
        objects
            .routines
            .retain(|routine| holds(&routine.name, &pattern));
        found.extend(objects_of(objects).into_iter().map(|entry| Entry {
            schema: Some(schema.clone()),
            ..entry
        }));
    }
    Ok(found)
}

/// Whether `name` holds the parts of the lower-case `pattern` between its `*`, in order.
fn holds(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let mut rest = name.as_str();
    pattern.split('*').all(|part| {
        let after = rest.split_once(part).map(|(_, after)| after);
        rest = after.unwrap_or(rest);
        after.is_some()
    })
}

/// The routine's name, with what tells it apart from its overloads.
pub(super) fn routine_name(routine: &RoutineEntry) -> String {
    if routine.arguments.is_empty() {
        routine.name.clone()
    } else {
        format!("{}({})", routine.name, routine.arguments)
    }
}

fn objects_of(objects: SchemaObjects) -> Vec<Entry> {
    let entry = |kind| {
        move |name| Entry {
            schema: None,
            kind,
            name,
        }
    };
    let tables = objects.tables.into_iter().map(|table| table.name);
    let routines = objects.routines.into_iter().map(|routine| {
        let kind = match routine.kind {
            RoutineKind::Function => "function",
            RoutineKind::Procedure => "procedure",
        };
        entry(kind)(routine_name(&routine))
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

/// The page `filter` asks for of what was `found`.
fn page(mut found: Vec<Entry>, filter: &ObjectFilter) -> Page {
    if let Some(kind) = &filter.kind {
        found.retain(|entry| entry.kind == kind);
    }
    let total = found.len();
    let limit = filter.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let wanted = found.into_iter().skip(filter.offset).take(limit).collect();
    let (items, _) = fitting(wanted, &mut 0);
    let end = filter.offset.saturating_add(items.len());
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

#[cfg(test)]
mod tests {
    use df_driver_api::TableEntry;

    use super::*;
    use crate::test_session::Scripted;

    #[test]
    fn a_pattern_is_part_of_the_name_in_any_case() {
        for (name, pattern, expected) in [
            ("Order_Items", "item", true),
            ("Order_Items", "", true),
            ("Order_Items", "order*items", true),
            ("Order_Items", "*items*", true),
            ("Order_Items", "items*order", false),
            ("Order_Items", "o%s", false),
            ("aba", "ab*ba", false),
        ] {
            assert_eq!(holds(name, pattern), expected, "{pattern} in {name}");
        }
    }

    #[tokio::test]
    async fn a_search_goes_through_every_schema_and_not_through_arguments() {
        let routine = RoutineEntry {
            name: "total".to_owned(),
            kind: RoutineKind::Function,
            arguments: "item integer".to_owned(),
        };
        let table = TableEntry {
            name: "items".to_owned(),
            ..TableEntry::default()
        };
        let mut session = Scripted {
            objects: SchemaObjects {
                tables: vec![table],
                views: vec!["orders".to_owned()],
                routines: vec![routine],
                ..SchemaObjects::default()
            },
            ..Scripted::default()
        };
        let entry = |schema: &str, kind, name: &str| Entry {
            schema: Some(schema.to_owned()),
            kind,
            name: name.to_owned(),
        };
        let found = matching(&mut session, "ITEM", None).await.unwrap();
        let expected = ["a", "b"].map(|schema| entry(schema, "table", "items"));
        assert_eq!(found, expected);
        let found = matching(&mut session, "tot", Some("b")).await.unwrap();
        assert_eq!(found, [entry("b", "function", "total(item integer)")]);
    }
}
