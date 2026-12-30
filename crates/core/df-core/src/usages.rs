//! "Find usages": what names an object. The catalog says which foreign keys and views do;
//! routines and the user's own SQL are read as text.

use std::ops::Range;
use std::sync::Arc;

use df_driver_api::{DriverError, ErrorKind, SchemaObjects, Session};
use df_sql::ddl;
use df_sql::references::{calls, routine_body, table_references};

use crate::{CoreError, ObjectIndex, ObjectKind, ObjectPath};

/// An object that uses another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usage {
    pub by: ObjectPath,
    /// The foreign key, when that is what uses it.
    pub foreign_key: Option<String>,
}

/// What [`usages`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usages {
    pub found: Vec<Usage>,
    /// The kinds the driver could not read, which may use it too.
    pub unread: Vec<ObjectKind>,
}

/// The objects of `listed` that use `target`: its schemas with what they hold, all of the
/// connection the target is on. Every one is read from the server.
pub async fn usages(
    session: &mut dyn Session,
    target: &ObjectPath,
    listed: &[(String, Arc<SchemaObjects>)],
) -> Result<Usages, CoreError> {
    let schemas = listed
        .iter()
        .map(|(name, objects)| (name.as_str(), objects.as_ref()));
    let index = ObjectIndex::new([(target.connection.as_ref(), schemas)]);
    let Usages {
        mut found,
        mut unread,
    } = Usages::default();
    for (schema, objects) in listed {
        let mut add = |kind, name: &str, foreign_key| {
            let by = ObjectPath {
                connection: target.connection.clone(),
                schema: schema.clone(),
                kind,
                name: name.to_owned(),
            };
            let usage = Usage { by, foreign_key };
            // A routine is one object, whatever its overloads.
            if usage.by != *target && !found.contains(&usage) {
                found.push(usage);
            }
        };
        // Only relations have foreign keys to them.
        if target.kind != ObjectKind::Routine {
            for table in &objects.tables {
                let details = readable(session.describe_table(schema, &table.name).await)?;
                for key in details.into_iter().flat_map(|details| details.foreign_keys) {
                    if is(target, &key.referenced_schema, &key.referenced_table) {
                        add(ObjectKind::Table, &table.name, Some(key.name));
                    }
                }
            }
        }
        let views = objects.views.iter().map(|name| (ObjectKind::View, name));
        let materialized = objects.materialized_views.iter();
        let materialized = materialized.map(|name| (ObjectKind::MaterializedView, name));
        for (kind, name) in views.chain(materialized) {
            let Some(view) = readable(session.describe_view(schema, name).await)? else {
                if !unread.contains(&kind) {
                    unread.push(kind);
                }
                continue;
            };
            // Dropped since it was listed.
            let Some(view) = view else { continue };
            let uses = match target.kind {
                ObjectKind::Routine => !usages_in(&view.source, target, &index).is_empty(),
                _ => view
                    .reads
                    .iter()
                    .any(|(schema, name)| is(target, schema, name)),
            };
            if uses {
                add(kind, name, None);
            }
        }
        for routine in &objects.routines {
            let signature = ddl::routine_signature(schema, &routine.name, &routine.arguments);
            let Some(source) = readable(session.routine_source(&signature).await)? else {
                if !unread.contains(&ObjectKind::Routine) {
                    unread.push(ObjectKind::Routine);
                }
                break;
            };
            if !usages_in(routine_body(&source), target, &index).is_empty() {
                add(ObjectKind::Routine, &routine.name, None);
            }
        }
    }
    Ok(Usages { found, unread })
}

/// Where `sql` names `target`, as byte ranges. Whether a name stands for it is what
/// `index` says of the target's connection.
pub fn usages_in(sql: &str, target: &ObjectPath, index: &ObjectIndex) -> Vec<Range<usize>> {
    let named: Vec<_> = match target.kind {
        ObjectKind::Routine => calls(sql)
            .into_iter()
            .map(|call| (call.qualifier, call.name))
            .collect(),
        _ => table_references(sql)
            .into_iter()
            .map(|reference| (reference.schema, reference.table))
            .collect(),
    };
    named
        .into_iter()
        // The index is read through for each name that is left.
        .filter(|(_, name)| name.name.eq_ignore_ascii_case(&target.name))
        .filter(|(schema, name)| {
            let schema = schema.as_ref().map(|schema| schema.name.as_str());
            index.named(&target.connection, schema, &name.name) == Some(target)
        })
        .map(|(_, name)| name.span)
        .collect()
}

fn is(target: &ObjectPath, schema: &str, name: &str) -> bool {
    target.schema == schema && target.name == name
}

/// `None` for what the driver cannot read of any object.
fn readable<T>(read: Result<T, DriverError>) -> Result<Option<T>, CoreError> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(error) if error.kind == ErrorKind::Unsupported => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::{
        ForeignKey, RoutineEntry, RoutineKind, TableDetails, TableEntry, ViewDefinition,
    };

    use super::*;
    use crate::test_session::Scripted;

    fn objects() -> SchemaObjects {
        SchemaObjects {
            tables: vec![TableEntry {
                name: "orders".into(),
                ..TableEntry::default()
            }],
            views: vec!["totals".into(), "other".into()],
            routines: vec![RoutineEntry {
                name: "tax".into(),
                kind: RoutineKind::Function,
                arguments: "numeric".into(),
            }],
            ..SchemaObjects::default()
        }
    }

    fn path(schema: &str, kind: ObjectKind, name: &str) -> ObjectPath {
        ObjectPath {
            connection: "shop".into(),
            schema: schema.into(),
            kind,
            name: name.into(),
        }
    }

    fn view(name: &str, source: &str, reads: &str) -> ViewDefinition {
        ViewDefinition {
            schema: "public".into(),
            name: name.into(),
            materialized: false,
            source: source.into(),
            comment: None,
            options: Vec::new(),
            reads: vec![("public".into(), reads.into())],
        }
    }

    #[tokio::test]
    async fn foreign_keys_views_and_calls_use_an_object() {
        let key = ForeignKey {
            name: "parent".into(),
            columns: vec!["parent_id".into()],
            referenced_schema: "public".into(),
            referenced_table: "customers".into(),
            referenced_columns: vec!["id".into()],
        };
        let mut session = Scripted {
            details: Some(TableDetails {
                foreign_keys: vec![key],
                ..TableDetails::default()
            }),
            views: vec![
                view("totals", "select tax(total) from orders", "orders"),
                view("other", "select 1", "customers"),
            ],
            ..Scripted::default()
        };
        let listed = [("public".to_owned(), Arc::new(objects()))];
        for (target, expected) in [
            (
                path("public", ObjectKind::Table, "customers"),
                vec!["orders parent", "other"],
            ),
            (path("public", ObjectKind::Table, "orders"), vec!["totals"]),
            (path("public", ObjectKind::Routine, "tax"), vec!["totals"]),
            (path("old", ObjectKind::Table, "customers"), vec![]),
        ] {
            let found = usages(&mut session, &target, &listed).await.unwrap();
            // The routine's source is not scripted.
            assert_eq!(found.unread, [ObjectKind::Routine]);
            let found: Vec<_> = found
                .found
                .iter()
                .map(|usage| match &usage.foreign_key {
                    Some(key) => format!("{} {key}", usage.by.name),
                    None => usage.by.name.clone(),
                })
                .collect();
            assert_eq!(found, expected, "{target:?}");
        }
    }

    #[test]
    fn a_text_names_the_object_its_schema_says() {
        let (public, old) = (objects(), objects());
        let index = ObjectIndex::new([("shop", [("public", &public), ("old", &old)])]);
        let orders = path("public", ObjectKind::Table, "orders");
        let old_orders = path("old", ObjectKind::Table, "orders");
        let tax = path("public", ObjectKind::Routine, "tax");
        for (sql, target, expected) in [
            ("select * from orders o join old.orders", &orders, 1),
            ("select * from orders o join old.orders", &old_orders, 1),
            ("update Orders set orders = 1", &orders, 1),
            ("select orders from t", &orders, 0),
            ("select tax(1), old.tax(2), tax", &tax, 1),
            ("select 'from orders'", &orders, 0),
        ] {
            let found = usages_in(sql, target, &index);
            assert_eq!(found.len(), expected, "{sql}");
            for range in found {
                assert_eq!(sql[range].to_lowercase(), target.name, "{sql}");
            }
        }
    }
}
