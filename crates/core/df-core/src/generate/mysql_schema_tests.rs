//! The script of a MySQL database, against a scripted session.

use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, Engine, SchemaDefaults,
    SequenceDefinition, TableDefinition, TableEntry, ViewDefinition,
};

use super::schema_ddl;
use crate::CoreError;
use crate::test_session::Scripted;

/// A table with a column `id` and a foreign key to each of `references`.
fn table(name: &str, references: &[&str]) -> (String, TableDefinition) {
    let key = |other: &&str| ConstraintDefinition {
        name: format!("{name}_{other}"),
        definition: format!("FOREIGN KEY (`id`) REFERENCES `a`.`{other}` (`id`)"),
        references: Some(("a".to_owned(), (*other).to_owned())),
    };
    let definition = TableDefinition {
        ordinary: true,
        columns: vec![ColumnDefinition {
            name: "id".to_owned(),
            type_name: "int".to_owned(),
            ..ColumnDefinition::default()
        }],
        constraints: references.iter().map(key).collect(),
        ..TableDefinition::default()
    };
    (name.to_owned(), definition)
}

fn view(name: &str, reads: &[&str]) -> ViewDefinition {
    ViewDefinition {
        schema: "a".to_owned(),
        name: name.to_owned(),
        materialized: false,
        source: format!("select {name}"),
        comment: None,
        options: Vec::new(),
        reads: reads
            .iter()
            .map(|read| ("a".to_owned(), (*read).to_owned()))
            .collect(),
    }
}

fn database(tables: Vec<(String, TableDefinition)>, views: Vec<ViewDefinition>) -> Scripted {
    let mut session = Scripted {
        defaults: Some(SchemaDefaults {
            character_set: "latin1".to_owned(),
            collation: "latin1_bin".to_owned(),
        }),
        ..Scripted::default()
    };
    session.objects.tables = tables
        .iter()
        .map(|(name, definition)| TableEntry {
            name: name.clone(),
            partitioned: !definition.ordinary,
            ..TableEntry::default()
        })
        .collect();
    session.objects.views = views.iter().map(|view| view.name.clone()).collect();
    session.tables = tables;
    session.views = views;
    session
}

async fn script(session: &mut Scripted) -> String {
    schema_ddl(Engine::MySql, session, "a")
        .await
        .expect("scripts")
}

/// The first words of each statement, with the object it creates or changes.
fn steps(script: &str) -> Vec<String> {
    df_sql::split(script)
        .iter()
        .map(|statement| {
            let words = statement.text.split_whitespace();
            let words: Vec<&str> = words.collect();
            let object = words
                .iter()
                .find(|word| word.starts_with('`'))
                .expect("an object");
            format!("{} {object}", words[0])
        })
        .collect()
}

const DATABASE: &str = "create database `a` character set latin1 collate latin1_bin;\n";

#[tokio::test]
async fn an_empty_database_is_only_created() {
    let mut session = database(Vec::new(), Vec::new());
    assert_eq!(script(&mut session).await, DATABASE);
}

#[tokio::test]
async fn a_database_that_is_not_there_is_refused() {
    let refused = schema_ddl(Engine::MySql, &mut Scripted::default(), "a").await;
    assert!(
        matches!(refused, Err(CoreError::SchemaNotFound(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn sequences_come_before_the_tables_that_read_them() {
    let mut numbered = table("t", &[]);
    numbered.1.columns[0].default = ColumnDefault::Expression("nextval(`a`.`s`)".to_owned());
    let mut session = database(vec![numbered], Vec::new());
    session.sequences = vec![SequenceDefinition {
        schema: "a".to_owned(),
        name: "s".to_owned(),
        data_type: "bigint".to_owned(),
        start: 5,
        increment: 2,
        min_value: 1,
        max_value: 99,
        cache: 0,
        cycle: true,
        comment: Some("ids".to_owned()),
        owned_by: None,
    }];
    let script = schema_ddl(Engine::MariaDb, &mut session, "a").await;
    assert_eq!(
        script.expect("scripts"),
        format!(
            "{DATABASE}\
             create sequence `a`.`s` start with 5 minvalue 1 maxvalue 99 increment by 2 \
             nocache cycle comment = 'ids';\n\
             create table `a`.`t` (\n    `id` int default nextval(`a`.`s`)\n);\n"
        )
    );
}

#[tokio::test]
async fn tables_follow_the_ones_their_keys_point_to() {
    let tables = vec![
        table("c", &["b"]),
        table("b", &["a_", "b"]),
        table("a_", &[]),
    ];
    let script = script(&mut database(tables, Vec::new())).await;
    assert_eq!(
        steps(&script),
        [
            "create `a`",
            "create `a`.`a_`",
            "create `a`.`b`",
            "create `a`.`c`"
        ]
    );
    // The key of a table to itself stays with it.
    assert!(script.contains("constraint `b_b` FOREIGN KEY"), "{script}");
}

#[tokio::test]
async fn the_key_that_closes_a_cycle_is_added_after_the_tables() {
    let tables = vec![table("x", &["y"]), table("y", &["x"]), table("z", &[])];
    let script = script(&mut database(tables, Vec::new())).await;
    assert_eq!(
        script,
        format!(
            "{DATABASE}\
             create table `a`.`z` (\n    `id` int\n);\n\
             create table `a`.`x` (\n    `id` int\n);\n\
             create table `a`.`y` (\n    `id` int,\n    \
             constraint `y_x` FOREIGN KEY (`id`) REFERENCES `a`.`x` (`id`)\n);\n\
             alter table `a`.`x` add constraint `x_y` \
             FOREIGN KEY (`id`) REFERENCES `a`.`y` (`id`);\n"
        )
    );
}

#[tokio::test]
async fn views_follow_the_tables_and_the_views_they_read() {
    let views = vec![view("by_first", &["first"]), view("first", &["t"])];
    let script = script(&mut database(vec![table("t", &[])], views)).await;
    assert_eq!(
        steps(&script),
        [
            "create `a`",
            "create `a`.`t`",
            "create `a`.`first`",
            "create `a`.`by_first`"
        ]
    );
}

#[tokio::test]
async fn leaves_out_what_cannot_be_created_and_what_reads_it() {
    let mut parted = table("p", &[]);
    parted.1.ordinary = false;
    let views = vec![
        view("on_broken", &["broken"]),
        view("broken", &[]),
        view("on_parted", &["p"]),
        view("on_on_parted", &["on_parted"]),
        view("kept", &[]),
    ];
    let mut session = database(vec![parted], views);
    session.refused = vec!["broken".to_owned()];
    assert_eq!(
        script(&mut session).await,
        format!(
            "-- not included, a partitioned table: `a`.`p`\n\
             -- not included, the view broken is refused: `a`.`broken`\n\
             -- not included, reads `a`.`broken`, which is not included: `a`.`on_broken`\n\
             -- not included, reads `a`.`p`, which is not included: `a`.`on_parted`\n\
             -- not included, reads `a`.`on_parted`, which is not included: \
             `a`.`on_on_parted`\n\
             {DATABASE}\
             create view `a`.`kept` as\nselect kept;\n"
        )
    );
}
