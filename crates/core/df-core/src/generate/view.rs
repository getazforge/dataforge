//! The script of one view or materialized view.

use df_driver_api::{Engine, IndexDefinition, Session, ViewDefinition};
use df_sql::ddl;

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
    let view = session
        .describe_view(schema, name)
        .await?
        .ok_or_else(|| CoreError::ObjectNotFound(format!("view {schema}.{name}")))?;
    // Only a materialized view can be indexed; its indexes are listed as a table's are.
    let indexes = if view.materialized {
        let definition = session.table_definition(schema, name).await?;
        definition.map(|found| found.indexes).unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok(script(&statements(&view, &indexes)))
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
