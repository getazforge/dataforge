//! The statements of views and materialized views.

use df_driver_api::{Engine, IndexDefinition, Session, ViewDefinition};
use df_sql::{Dialect, ddl};

use super::order::dependency_order;
use super::{mssql_view, mysql_view, script, sqlite_view};
use crate::CoreError;
use crate::schema::{create_statement, dialect_of};

/// The script of a view or a materialized view, in its own schema: the statement that
/// creates it, its comment and its indexes. A materialized view is created empty.
///
/// On the other engines it is the one statement that creates the view; MySQL's schema is
/// the database.
pub async fn view_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
    name: &str,
) -> Result<String, CoreError> {
    let dialect = dialect_of(engine)?;
    let (view, indexes) = read(session, schema, name).await?;
    let statements = match dialect {
        Dialect::Postgres => statements(&view, &indexes),
        Dialect::MySql => vec![mysql_view::statement(&view)?],
        Dialect::Sqlite => vec![sqlite_view::statement(&view)?],
        Dialect::SqlServer => vec![mssql_view::statement(&view)?],
    };
    Ok(script(&statements))
}

/// Refuses what only a PostgreSQL view can have.
pub(super) fn refuse_extras(engine: Engine, view: &ViewDefinition) -> Result<(), CoreError> {
    if view.materialized {
        return Err(refused(engine, view, "`materialized`"));
    }
    if view.comment.is_some() {
        return Err(refused(engine, view, "a comment"));
    }
    Ok(())
}

/// The error for a view with `what`, which its statement would not carry over.
pub(super) fn refused(engine: Engine, view: &ViewDefinition, what: &str) -> CoreError {
    let name = format!("{}.{}", view.schema, view.name);
    CoreError::UnexpectedResult(format!("{what} on the {engine} view {name}"))
}

/// The views of a schema script.
pub(super) struct SchemaViews {
    pub(super) statements: Vec<String>,
    /// Each view that cannot be created, with the relation it reads that the script
    /// does not create.
    pub(super) left_out: Vec<(String, String)>,
}

/// The views `names` of `schema`, each one after those of them it reads, and otherwise
/// in the given order. One that reads a relation in `unscripted`, or such a view, is
/// left out.
pub(super) async fn schema_statements(
    session: &mut dyn Session,
    schema: &str,
    names: &[String],
    unscripted: &[String],
) -> Result<SchemaViews, CoreError> {
    let mut views = Vec::with_capacity(names.len());
    for name in names {
        views.push(read(session, schema, name).await?);
    }
    let definitions: Vec<&ViewDefinition> = views.iter().map(|(view, _)| view).collect();
    let (order, left_out) = in_read_order(schema, &definitions, unscripted);
    let statements = order
        .into_iter()
        .map(|index| &views[index])
        .flat_map(|(view, indexes)| statements(view, indexes))
        .collect();
    Ok(SchemaViews {
        statements,
        left_out,
    })
}

/// The positions of the views of `schema` a script creates, each one after those it
/// reads, and each view left out with the relation it reads that the script does not
/// create: one in `unscripted`, or another such view.
pub(super) fn in_read_order(
    schema: &str,
    views: &[&ViewDefinition],
    unscripted: &[String],
) -> (Vec<usize>, Vec<(String, String)>) {
    let position = |(read_schema, read_name): &(String, String)| {
        views
            .iter()
            .position(|view| read_schema == schema && view.name == *read_name)
    };
    let dependencies: Vec<Vec<usize>> = views
        .iter()
        .map(|view| view.reads.iter().filter_map(position).collect())
        .collect();
    let mut order = dependency_order(&dependencies);
    let ordered: Vec<&ViewDefinition> = order.iter().map(|&index| views[index]).collect();
    let left_out = unscriptable(schema, &ordered, unscripted);
    order.retain(|&index| !left_out.iter().any(|(name, _)| *name == views[index].name));
    (order, left_out)
}

/// Searches until nothing new is found, since views that read each other in a cycle
/// cannot all come after what they read.
fn unscriptable(
    schema: &str,
    views: &[&ViewDefinition],
    unscripted: &[String],
) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    loop {
        let missing =
            |name: &String| unscripted.contains(name) || found.iter().any(|(view, _)| view == name);
        let next = views
            .iter()
            .filter(|view| !missing(&view.name))
            .find_map(|view| {
                let (_, read) = view
                    .reads
                    .iter()
                    .find(|(read_schema, read)| read_schema == schema && missing(read))?;
                Some((view.name.clone(), read.clone()))
            });
        let Some(next) = next else {
            return found;
        };
        found.push(next);
    }
}

/// A view and its indexes, which only a materialized view can have.
async fn read(
    session: &mut dyn Session,
    schema: &str,
    name: &str,
) -> Result<(ViewDefinition, Vec<IndexDefinition>), CoreError> {
    let view = session
        .describe_view(schema, name)
        .await?
        .ok_or_else(|| CoreError::ObjectNotFound(format!("view {schema}.{name}")))?;
    // A materialized view's indexes are listed as a table's are.
    let indexes = if view.materialized {
        let definition = session.table_definition(schema, name).await?;
        definition.map(|found| found.indexes).unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok((view, indexes))
}

fn statements(view: &ViewDefinition, indexes: &[IndexDefinition]) -> Vec<String> {
    let ViewDefinition {
        schema,
        name,
        materialized,
        source,
        comment,
        options,
        reads: _,
    } = view;
    let (create, comment_on): (fn(_, _, _, _) -> _, fn(_, _, _) -> _) = if *materialized {
        (
            ddl::create_materialized_view,
            ddl::comment_on_materialized_view,
        )
    } else {
        (ddl::create_view, ddl::comment_on_view)
    };
    let mut statements = vec![create(schema, name, options, source)];
    statements.extend(
        comment
            .as_deref()
            .map(|comment| comment_on(schema, name, comment)),
    );
    statements.extend(
        indexes
            .iter()
            .map(|index| create_statement(index, schema, index.unique)),
    );
    statements
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(materialized: bool, comment: Option<&str>) -> ViewDefinition {
        ViewDefinition {
            schema: "s".to_owned(),
            name: "Totals".to_owned(),
            materialized,
            source: " SELECT t.a\n   FROM s.t;".to_owned(),
            comment: comment.map(str::to_owned),
            options: Vec::new(),
            reads: Vec::new(),
        }
    }

    #[test]
    fn scripts_a_view_and_its_comment() {
        let cases = [
            (
                view(false, None),
                "create view s.\"Totals\" as\nSELECT t.a\n   FROM s.t;\n",
            ),
            (
                view(false, Some("sums")),
                "create view s.\"Totals\" as\nSELECT t.a\n   FROM s.t;\n\
                 comment on view s.\"Totals\" is 'sums';\n",
            ),
        ];
        for (view, expected) in cases {
            assert_eq!(script(&statements(&view, &[])), expected);
        }
    }

    #[test]
    fn scripts_a_materialized_view_with_its_indexes_after_it() {
        let index = IndexDefinition {
            schema: "s".to_owned(),
            name: "by_a".to_owned(),
            table: "Totals".to_owned(),
            unique: true,
            method: "btree".to_owned(),
            elements: "(a)".to_owned(),
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        };
        assert_eq!(
            script(&statements(&view(true, Some("sums")), &[index])),
            "create materialized view s.\"Totals\" as\nSELECT t.a\n   FROM s.t\nwith no data;\n\
             comment on materialized view s.\"Totals\" is 'sums';\n\
             create unique index by_a on s.\"Totals\" (a);\n"
        );
    }
}
