//! The statements of views and materialized views.

use df_driver_api::{Engine, IndexDefinition, Session, ViewDefinition};
use df_sql::ddl;

use super::order::dependency_order;
use super::script;
use crate::CoreError;
use crate::schema::{create_statement, postgres_only};

/// The script of a view or a materialized view, in its own schema: the statement that
/// creates it, its comment and its indexes. A materialized view is created empty.
pub async fn view_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
    name: &str,
) -> Result<String, CoreError> {
    postgres_only(engine)?;
    let (view, indexes) = read(session, schema, name).await?;
    Ok(script(&statements(&view, &indexes)))
}

/// The statements of the views `names` of `schema`, each one after those of them it
/// reads, and otherwise in the given order.
pub(super) async fn schema_statements(
    session: &mut dyn Session,
    schema: &str,
    names: &[String],
) -> Result<Vec<String>, CoreError> {
    let mut views = Vec::with_capacity(names.len());
    for name in names {
        views.push(read(session, schema, name).await?);
    }
    let position = |(read_schema, read_name): &(String, String)| {
        names
            .iter()
            .position(|name| read_schema == schema && name == read_name)
    };
    let dependencies: Vec<Vec<usize>> = views
        .iter()
        .map(|(view, _)| view.reads.iter().filter_map(position).collect())
        .collect();
    Ok(dependency_order(&dependencies)
        .into_iter()
        .flat_map(|index| {
            let (view, indexes) = &views[index];
            statements(view, indexes)
        })
        .collect())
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
