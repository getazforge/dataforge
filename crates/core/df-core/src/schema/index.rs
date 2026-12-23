//! Changing an existing index. PostgreSQL has no statement that does it in place, so the
//! index is dropped and created again from the catalog's description of it.

use df_driver_api::{Engine, IndexDefinition};
use df_sql::ddl;

use super::ScriptConfirmation;
use super::dialect::Dialect;
use crate::CoreError;

impl ScriptConfirmation {
    /// Makes the index unique or not; empty when it already is what was asked. The
    /// comment, tablespace and table settings that go with the old index are restored.
    pub fn modify_index(
        engine: Engine,
        index: &IndexDefinition,
        unique: bool,
    ) -> Result<Self, CoreError> {
        Dialect::postgres_only(engine)?;
        if index.unique == unique {
            return Ok(Self::new([]));
        }
        let IndexDefinition {
            schema,
            name,
            table,
            ..
        } = index;
        let restore = [
            index
                .comment
                .as_deref()
                .map(|comment| ddl::comment_on_index(schema, name, comment)),
            index
                .tablespace
                .as_deref()
                .map(|space| ddl::set_index_tablespace(schema, name, space)),
            index
                .clustered
                .then(|| ddl::cluster_on_index(schema, table, name)),
            index
                .replica_identity
                .then(|| ddl::replica_identity_using_index(schema, table, name)),
        ];
        Ok(Self::new(
            [
                ddl::drop_index(schema, name),
                create_statement(index, schema, unique),
            ]
            .into_iter()
            .chain(restore.into_iter().flatten()),
        ))
    }
}

/// The statement that creates `index` on its table's namesake in `schema`.
pub(crate) fn create_statement(index: &IndexDefinition, schema: &str, unique: bool) -> String {
    let method = (index.method != "btree").then_some(index.method.as_str());
    let elements = ddl::lowercase_keywords(&index.elements);
    ddl::create_index(schema, &index.table, &index.name, unique, method, &elements)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> IndexDefinition {
        IndexDefinition {
            schema: "s".to_owned(),
            name: "i".to_owned(),
            table: "t".to_owned(),
            unique: false,
            method: "btree".to_owned(),
            elements: "(a) WHERE (a > 0)".to_owned(),
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        }
    }

    #[test]
    fn recreates_the_index_with_what_went_with_it() {
        let decorated = IndexDefinition {
            unique: true,
            elements: "(a)".to_owned(),
            comment: Some("by a".to_owned()),
            tablespace: Some("fast".to_owned()),
            clustered: true,
            replica_identity: true,
            ..index()
        };
        let cases = [
            (
                index(),
                true,
                "drop index s.i;\ncreate unique index i on s.t (a) where (a > 0);",
            ),
            (
                decorated,
                false,
                "drop index s.i;\ncreate index i on s.t (a);\ncomment on index s.i is 'by a';\n\
                 alter index s.i set tablespace fast;\nalter table s.t cluster on i;\n\
                 alter table s.t replica identity using index i;",
            ),
            (index(), false, ""),
        ];
        for (index, unique, expected) in cases {
            let confirmation = ScriptConfirmation::modify_index(Engine::Postgres, &index, unique)
                .expect("supported");
            assert_eq!(confirmation.script(), expected);
        }
    }
}
