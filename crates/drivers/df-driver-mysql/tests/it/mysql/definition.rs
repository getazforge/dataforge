//! A table's definition, read from a real server. They run when `DF_TEST_MYSQL_PORT` is
//! set, with the variables of the driver's tests. Each test works in its own tables.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::unwrap_used)]

mod support;

use df_driver_api::{ColumnDefault, ColumnDefinition, ErrorKind, Session};
use support::{DropOnExit, run, session, var};

fn expression(value: &str) -> ColumnDefault {
    ColumnDefault::Expression(value.to_owned())
}

fn column(name: &str, type_name: &str, default: ColumnDefault) -> ColumnDefinition {
    ColumnDefinition {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        default,
        ..ColumnDefinition::default()
    }
}

fn not_null(column: ColumnDefinition) -> ColumnDefinition {
    ColumnDefinition {
        not_null: true,
        ..column
    }
}

#[tokio::test]
async fn reads_everything_a_table_is_made_of() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let parent = format!("df_it_def_parent_{}", std::process::id());
    let table = format!("df_it_def_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table {table}"), format!("table {parent}")]);
    run(
        &mut s,
        &format!("create table {parent} (id int primary key)"),
    )
    .await;
    run(
        &mut s,
        &format!(
            "create table {table} (\
             id int unsigned not null auto_increment primary key, \
             code varchar(20) collate utf8mb4_bin not null default 'it''s \\\\ é' \
               comment 'a ''quoted'' \\\\ comment', \
             qty bigint default 7, \
             flags bit(8) default b'101', \
             raw varbinary(8) default 0x610062, \
             pad binary(3) default 0x00ff, \
             at timestamp(3) not null default current_timestamp(3) \
               on update current_timestamp(3), \
             seen datetime on update current_timestamp, \
             label varchar(40) default (concat('é', 'a''b')), \
             twice bigint as (qty * 2) virtual not null, \
             shout varchar(40) as (upper(concat(code, 'ñ'))) stored, \
             place point srid 4326, \
             parent_id int, \
             unique key by_code (code(5), qty), \
             key by_qty (qty desc), \
             key by_label ((lower(label))) comment 'lower' invisible, \
             constraint `{table}_qty` check (qty >= 0), \
             constraint `{table}_parent` foreign key (parent_id) references {parent} (id) \
               on delete set null\
             ) comment 'every ''thing'''"
        ),
    )
    .await;

    let definition = s
        .table_definition(&database, &table)
        .await
        .unwrap()
        .unwrap();

    assert!(definition.ordinary);
    assert_eq!(definition.comment.as_deref(), Some("every 'thing'"));
    assert_eq!(definition.partition_of, None);
    assert_eq!(definition.partitions, []);
    let numbered = ColumnDefault::Identity { always: false };
    let generated = |expression: &str, stored| ColumnDefault::Generated {
        expression: expression.to_owned(),
        stored,
    };
    let columns = [
        not_null(column("id", "int unsigned", numbered)),
        not_null(ColumnDefinition {
            collation: Some("utf8mb4_bin".to_owned()),
            comment: Some(r"a 'quoted' \ comment".to_owned()),
            ..column("code", "varchar(20)", expression(r"'it''s \\ é'"))
        }),
        column("qty", "bigint", expression("'7'")),
        column("flags", "bit(8)", expression("b'101'")),
        column("raw", "varbinary(8)", expression("0x610062")),
        column("pad", "binary(3)", expression("0x00FF00")),
        not_null(column(
            "at",
            "timestamp(3)",
            expression("CURRENT_TIMESTAMP(3) on update CURRENT_TIMESTAMP(3)"),
        )),
        column(
            "seen",
            "datetime",
            expression("null on update CURRENT_TIMESTAMP"),
        ),
        column(
            "label",
            "varchar(40)",
            expression(r"(concat(_utf8mb4'é',_utf8mb4'a\'b'))"),
        ),
        not_null(column("twice", "bigint", generated("(`qty` * 2)", false))),
        column(
            "shout",
            "varchar(40)",
            generated("upper(concat(`code`,_utf8mb4'ñ'))", true),
        ),
        column("place", "point srid 4326", ColumnDefault::None),
        column("parent_id", "int", ColumnDefault::None),
    ];
    assert_eq!(definition.columns, columns);

    let constraints: Vec<(&str, &str)> = definition
        .constraints
        .iter()
        .map(|c| (c.name.as_str(), c.definition.as_str()))
        .collect();
    let check = format!("{table}_qty");
    let foreign = format!("{table}_parent");
    let references = format!(
        "FOREIGN KEY (`parent_id`) REFERENCES `{database}`.`{parent}` (`id`) ON DELETE SET NULL"
    );
    assert_eq!(
        constraints,
        [
            ("by_code", "UNIQUE (`code`(5), `qty`)"),
            ("PRIMARY", "PRIMARY KEY (`id`)"),
            (check.as_str(), "CHECK ((`qty` >= 0))"),
            (foreign.as_str(), references.as_str()),
        ]
    );
    let indexes: Vec<(&str, &str, Option<&str>)> = definition
        .indexes
        .iter()
        .map(|i| (i.name.as_str(), i.elements.as_str(), i.comment.as_deref()))
        .collect();
    // The index MySQL made for the foreign key is not listed.
    assert_eq!(
        indexes,
        [
            ("by_label", "((lower(`label`))) INVISIBLE", Some("lower")),
            ("by_qty", "(`qty` desc)", None),
        ]
    );
}

#[tokio::test]
async fn there_is_no_definition_of_a_table_that_does_not_exist() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let missing = s.table_definition(&database, "df_it_nothing").await;
    assert_eq!(missing.unwrap(), None);
}

#[tokio::test]
async fn refuses_a_column_it_could_only_describe_in_part() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let table = format!("df_it_def_part_{}", std::process::id());
    let _cleanup = DropOnExit::new([format!("table {table}")]);
    for (definition, message) in [
        (
            "(a int, hidden int invisible)",
            "column hidden is invisible, which DataForge cannot keep yet",
        ),
        (
            "(at datetime not null on update current_timestamp)",
            "column at has `on update` and no default, which DataForge cannot keep yet",
        ),
    ] {
        run(&mut s, &format!("drop table if exists {table}")).await;
        run(&mut s, &format!("create table {table} {definition}")).await;
        let refused = s.table_definition(&database, &table).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Unsupported);
        assert_eq!(refused.message, message);
    }
}

#[tokio::test]
async fn reads_what_a_database_gives_its_tables() {
    let Some(mut s) = session().await else { return };
    let database = var("DF_TEST_MYSQL_DB", "shop");
    let defaults = s.schema_defaults(&database).await.unwrap().unwrap();
    assert!(
        defaults
            .collation
            .starts_with(&format!("{}_", defaults.character_set)),
        "{defaults:?}"
    );
    assert_eq!(s.schema_defaults("df_it_nothing").await.unwrap(), None);
}
