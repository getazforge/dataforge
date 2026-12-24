//! The script of a MySQL table, against a scripted session.

use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, Engine, IndexDefinition, TableDefinition,
};

use super::table_ddl;
use crate::CoreError;
use crate::test_session::Scripted;

fn column(name: &str, type_name: &str, default: ColumnDefault) -> ColumnDefinition {
    ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        default,
        ..ColumnDefinition::default()
    }
}

fn constraint(name: &str, definition: &str, to: Option<(&str, &str)>) -> ConstraintDefinition {
    ConstraintDefinition {
        name: name.to_owned(),
        definition: definition.to_owned(),
        references: to.map(|(schema, table)| (schema.to_owned(), table.to_owned())),
    }
}

fn definition() -> TableDefinition {
    let id = ColumnDefinition {
        not_null: true,
        ..column("id", "int", ColumnDefault::Identity { always: false })
    };
    let code = ColumnDefinition {
        collation: Some("utf8mb4_bin".to_owned()),
        not_null: true,
        comment: Some(r"a 'code' \".to_owned()),
        ..column(
            "code",
            "varchar(20)",
            ColumnDefault::Expression("'x'".to_owned()),
        )
    };
    let generated = ColumnDefault::Generated {
        expression: "`at`".to_owned(),
        stored: true,
    };
    let place = ColumnDefinition {
        not_null: true,
        ..column("copy", "point srid 4326", generated)
    };
    TableDefinition {
        ordinary: true,
        comment: Some("it's".to_owned()),
        columns: vec![
            id,
            code,
            column("at", "point srid 4326", ColumnDefault::None),
            place,
        ],
        constraints: vec![
            constraint("PRIMARY", "PRIMARY KEY (`id`)", None),
            constraint("by_code", "UNIQUE (`code`) INVISIBLE", None),
            constraint("positive", "CHECK ((`id` > 0))", None),
            constraint(
                "other",
                "FOREIGN KEY (`id`) REFERENCES `shop`.`p` (`id`)",
                Some(("shop", "p")),
            ),
            constraint(
                "own",
                "FOREIGN KEY (`id`) REFERENCES `shop`.`t` (`id`) ON DELETE CASCADE",
                Some(("shop", "t")),
            ),
        ],
        indexes: vec![IndexDefinition {
            schema: "shop".to_owned(),
            name: "by_id".to_owned(),
            table: "t".to_owned(),
            unique: false,
            method: "btree".to_owned(),
            elements: "(`id` desc)".to_owned(),
            comment: Some("down".to_owned()),
            tablespace: None,
            clustered: false,
            replica_identity: false,
        }],
        ..TableDefinition::default()
    }
}

async fn ddl(found: TableDefinition, table: &str, target: &str) -> Result<String, CoreError> {
    let mut session = Scripted {
        tables: vec![("t".to_owned(), found)],
        ..Scripted::default()
    };
    table_ddl(Engine::MySql, &mut session, "shop", table, target).await
}

#[tokio::test]
async fn writes_the_whole_table_as_one_statement_in_the_target() {
    let script = ddl(definition(), "t", "copy").await.unwrap();
    assert_eq!(
        script,
        "create table `copy`.`t` (\n    \
         `id` int not null auto_increment,\n    \
         `code` varchar(20) collate utf8mb4_bin not null default 'x' comment 'a ''code'' \\\\',\n    \
         `at` point srid 4326,\n    \
         `copy` point generated always as (`at`) stored not null srid 4326,\n    \
         constraint `PRIMARY` PRIMARY KEY (`id`),\n    \
         constraint `by_code` UNIQUE (`code`) INVISIBLE,\n    \
         constraint `positive` CHECK ((`id` > 0)),\n    \
         constraint `other` FOREIGN KEY (`id`) REFERENCES `shop`.`p` (`id`),\n    \
         constraint `own` FOREIGN KEY (`id`) REFERENCES `copy`.`t` (`id`) ON DELETE CASCADE,\n    \
         index `by_id` (`id` desc) comment 'down'\n\
         ) comment = 'it''s';\n"
    );
}

#[tokio::test]
async fn refuses_what_it_cannot_create_whole() {
    // A view and a partitioned table are both read as not ordinary.
    let other = TableDefinition {
        ordinary: false,
        ..definition()
    };
    let refused = ddl(other, "t", "shop").await;
    assert!(matches!(refused, Err(CoreError::NotAPlainTable(name)) if name == "shop.t"));

    let missing = ddl(definition(), "gone", "shop").await;
    assert!(matches!(missing, Err(CoreError::TableNotFound(name)) if name == "shop.gone"));
}
