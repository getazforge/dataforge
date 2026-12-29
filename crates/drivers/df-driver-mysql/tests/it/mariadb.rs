//! What MariaDB does its own way, against a real server. The tests run when
//! `DF_TEST_MARIADB_PORT` is set (locally the `dfaudit-mariadb` container) and are skipped
//! otherwise; the other variables are those of `DF_TEST_MYSQL_*` with that prefix. Each
//! test works in its own objects.

use df_driver_api::{
    ColumnDefault, ColumnDefinition, Engine, ErrorKind, ExecOutcome, Session, TableDefinition,
};
use df_driver_mysql::{MySqlSession, connect};

use crate::support::{DropOnExit, mariadb_session, run, server_of};

fn database() -> String {
    let (config, _) = server_of(Engine::MariaDb, false).expect("the server is set");
    config.database
}

fn name(suffix: &str) -> String {
    format!("df_it_{suffix}_{}", std::process::id())
}

fn dropped(objects: &[String]) -> DropOnExit {
    DropOnExit::on(Engine::MariaDb, objects.iter().cloned())
}

async fn definition(s: &mut MySqlSession, table: &str) -> TableDefinition {
    let found = s.table_definition(&database(), table).await.unwrap();
    found.expect("the table exists")
}

fn sql(value: &str) -> ColumnDefault {
    ColumnDefault::Expression(value.to_owned())
}

#[tokio::test]
async fn names_the_server_and_keeps_its_catalog_apart() {
    let Some(mut s) = mariadb_session().await else {
        return;
    };
    let info = s.server_info().await.unwrap();
    assert_eq!(info.product, "MariaDB");
    assert!(info.version.contains("MariaDB"), "{}", info.version);
    let schemas = s.list_schemas().await.unwrap();
    assert!(schemas.contains(&database()), "{schemas:?}");
    assert!(!schemas.iter().any(|name| name == "mysql"), "{schemas:?}");
}

/// The server is asked what it is, so a profile that calls it MySQL works too.
#[tokio::test]
async fn a_mysql_profile_reaches_it_as_mariadb() {
    let Some((mut config, password)) = server_of(Engine::MariaDb, false) else {
        return;
    };
    config.engine = Engine::MySql;
    let mut s = connect(&config, Some(&password)).await.unwrap();
    assert_eq!(s.server_info().await.unwrap().product, "MariaDB");
    let details = s.describe_table(&config.database, "orders").await.unwrap();
    assert!(details.primary_key().is_some());
}

#[tokio::test]
async fn a_read_only_session_is_refused_writes_by_the_server() {
    let Some((config, password)) = server_of(Engine::MariaDb, true) else {
        return;
    };
    let mut s = connect(&config, Some(&password)).await.unwrap();
    let create = format!("create table {} (id int)", name("ma_read_only"));
    let refused = s.execute(&create, 1).await.unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("1792"));
}

#[tokio::test]
async fn reads_defaults_that_the_catalog_writes_as_sql() {
    let Some(mut s) = mariadb_session().await else {
        return;
    };
    let table = name("ma_defaults");
    let _cleanup = dropped(&[format!("table {table}")]);
    run(
        &mut s,
        &format!(
            "create table {table} (\
             id int not null auto_increment primary key, \
             quoted varchar(20) default 'it''s \\\\ é', \
             word varchar(9) not null default 'NULL', \
             nothing varchar(9), \
             qty int default 7, \
             at datetime default current_timestamp() on update current_timestamp(), \
             seen datetime on update current_timestamp(), \
             label varchar(40) default (concat('é', 'a''b')), \
             flags bit(3) default b'101', \
             raw varbinary(8) default 0xff0062, \
             twice int as (qty * 2) stored)"
        ),
    )
    .await;

    let columns = definition(&mut s, &table).await.columns;

    let defaults: Vec<(&str, &ColumnDefault)> = columns
        .iter()
        .map(|c| (c.name.as_str(), &c.default))
        .collect();
    let numbered = ColumnDefault::Identity { always: false };
    let generated = ColumnDefault::Generated {
        expression: "`qty` * 2".to_owned(),
        stored: true,
    };
    let now = "current_timestamp()";
    assert_eq!(
        defaults,
        [
            ("id", &numbered),
            ("quoted", &sql(r"'it''s \\ é'")),
            ("word", &sql("'NULL'")),
            ("nothing", &ColumnDefault::None),
            ("qty", &sql("7")),
            ("at", &sql(&format!("{now} on update {now}"))),
            ("seen", &sql(&format!("null on update {now}"))),
            ("label", &sql("concat('é','a\\'b')")),
            ("flags", &sql("b'101'")),
            ("raw", &sql("0xFF0062")),
            ("twice", &generated),
        ]
    );
}

#[tokio::test]
async fn reads_checks_keys_and_indexes() {
    let Some(mut s) = mariadb_session().await else {
        return;
    };
    let (parent, table, twin) = (name("ma_parent"), name("ma_child"), name("ma_twin"));
    let _cleanup = dropped(&[
        format!("table {table}"),
        format!("table {twin}"),
        format!("table {parent}"),
    ]);
    run(
        &mut s,
        &format!("create table {parent} (id int primary key)"),
    )
    .await;
    // A check's name is the table's own: this one must not show up in the other table.
    run(
        &mut s,
        &format!("create table {twin} (n int, constraint positive check (n > 100))"),
    )
    .await;
    run(
        &mut s,
        &format!(
            "create table {table} (id int primary key, n int check (n <> 5), doc json, \
             parent_id int, other_id int, key hidden (n desc) ignored, \
             constraint positive check (n > 0 and doc <> 'a\\\\b'), \
             constraint {table}_a foreign key (parent_id) references {parent} (id), \
             constraint {table}_b foreign key (other_id) references {parent} (id) \
               on delete cascade on update no action)"
        ),
    )
    .await;

    let found = definition(&mut s, &table).await;

    let check = |name: &str| {
        let column: &ColumnDefinition = found.columns.iter().find(|c| c.name == name).unwrap();
        column.check.as_deref()
    };
    assert_eq!(check("n"), Some("`n` <> 5"));
    assert_eq!(check("doc"), Some("json_valid(`doc`)"));
    assert_eq!(check("id"), None);
    let constraints: Vec<(&str, &str)> = found
        .constraints
        .iter()
        .map(|c| (c.name.as_str(), c.definition.as_str()))
        .collect();
    let database = database();
    let key = |column: &str, rules: &str| {
        format!("FOREIGN KEY (`{column}`) REFERENCES `{database}`.`{parent}` (`id`){rules}")
    };
    assert_eq!(
        constraints,
        [
            ("PRIMARY", "PRIMARY KEY (`id`)"),
            ("positive", r"CHECK (`n` > 0 and `doc` <> 'a\\b')"),
            (&*format!("{table}_a"), &*key("parent_id", "")),
            (
                &*format!("{table}_b"),
                &*key("other_id", " ON DELETE CASCADE ON UPDATE NO ACTION")
            ),
        ]
    );
    let [hidden] = found.indexes.as_slice() else {
        panic!("{:?}", found.indexes);
    };
    assert_eq!(hidden.elements, "(`n` desc) IGNORED");
}

#[tokio::test]
async fn lists_a_versioned_table_and_leaves_sequences_out_of_the_tables() {
    let Some(mut s) = mariadb_session().await else {
        return;
    };
    let (versioned, up, down) = (name("ma_versioned"), name("ma_seq_a"), name("ma_seq_b"));
    let _cleanup = dropped(&[
        format!("table {versioned}"),
        format!("sequence {up}"),
        format!("sequence {down}"),
    ]);
    run(
        &mut s,
        &format!("create table {versioned} (id int) with system versioning"),
    )
    .await;
    run(&mut s, &format!("create sequence {up}")).await;
    run(
        &mut s,
        &format!(
            "create sequence {down} start with 5 increment by -2 minvalue -10 maxvalue 50 \
             nocache cycle comment = 'back'"
        ),
    )
    .await;

    let objects = s.list_schema(&database()).await.unwrap();
    let mut sequences = s.sequence_definitions(&database()).await.unwrap();

    let tables: Vec<&str> = objects.tables.iter().map(|t| t.name.as_str()).collect();
    assert!(tables.contains(&versioned.as_str()), "{tables:?}");
    assert!(!tables.contains(&up.as_str()), "{tables:?}");
    // Its history is not in the definition, so no script is made of it.
    assert!(!definition(&mut s, &versioned).await.ordinary);
    sequences.retain(|sequence| [&up, &down].contains(&&sequence.name));
    let [first, second] = sequences.as_slice() else {
        panic!("{sequences:?}");
    };
    assert_eq!((first.start, first.increment, first.cache), (1, 1, 1000));
    assert_eq!((first.cycle, &first.comment), (false, &None));
    assert_eq!((second.start, second.increment, second.cache), (5, -2, 0));
    assert_eq!((second.min_value, second.max_value), (-10, 50));
    assert_eq!(
        (second.cycle, second.comment.as_deref()),
        (true, Some("back"))
    );
}

#[tokio::test]
async fn reads_a_view_and_what_it_reads() {
    let Some(mut s) = mariadb_session().await else {
        return;
    };
    let (table, first, second) = (name("ma_view_t"), name("ma_view_a"), name("ma_view_b"));
    let _cleanup = dropped(&[
        format!("view {second}"),
        format!("view {first}"),
        format!("table {table}"),
    ]);
    run(&mut s, &format!("create table {table} (id int, n int)")).await;
    run(
        &mut s,
        &format!(
            "create algorithm = merge sql security invoker view {first} as \
             select id, n from {table} where n > 0 with local check option"
        ),
    )
    .await;
    run(
        &mut s,
        &format!("create view {second} (`key`) as select id from {first}"),
    )
    .await;
    let database = database();

    let view = s.describe_view(&database, &first).await.unwrap().unwrap();
    let over = s.describe_view(&database, &second).await.unwrap().unwrap();

    assert_eq!(
        view.options,
        [
            "algorithm=MERGE",
            "sql_security=INVOKER",
            "check_option=LOCAL"
        ]
    );
    let from = format!("from `{database}`.`{table}`");
    assert!(view.source.contains(&from), "{}", view.source);
    assert_eq!(view.reads, [(database.clone(), table.clone())]);
    assert_eq!(over.reads, [(database.clone(), first.clone())]);

    run(&mut s, &format!("drop table {table}")).await;
    let broken = s.describe_view(&database, &first).await.unwrap_err();
    assert_eq!(broken.kind, ErrorKind::Unsupported);
}

#[tokio::test]
async fn shows_the_types_it_sends_its_own_way() {
    let Some(mut s) = mariadb_session().await else {
        return;
    };
    run(
        &mut s,
        "create temporary table df_it_types (a uuid, b inet6, c json, d timestamp)",
    )
    .await;
    let id = "123e4567-e89b-12d3-a456-426655440000";
    run(
        &mut s,
        &format!(
            "insert into df_it_types values ('{id}', '::1', '{{\"a\": 1}}', \
             '2025-01-02 03:04:05')"
        ),
    )
    .await;

    let ExecOutcome::Rows(set) = run(&mut s, "select * from df_it_types").await else {
        panic!("expected rows");
    };

    let shown = [id, "::1", "{\"a\": 1}", "2025-01-02 03:04:05"].map(|text| Some(text.to_owned()));
    assert_eq!(set.rows, [shown]);
    let types: Vec<&str> = set.columns.iter().map(|c| c.type_name.as_str()).collect();
    assert_eq!(types, ["char", "char", "text", "timestamp"]);
}
