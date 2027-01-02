//! The catalog calls behind DDL generation, against a real server. Runs when
//! `DF_TEST_PG_PORT` is set; see `postgres.rs` for the variables.

use df_driver_api::{
    ColumnDefault, ConnectionConfig, Engine, IdentityOptions, SequenceDefinition, Session, SslMode,
    TypeDefinition, TypeKind,
};
use df_driver_postgres::{PgSession, connect};

async fn session() -> Option<PgSession> {
    let Ok(port) = std::env::var("DF_TEST_PG_PORT") else {
        eprintln!("DF_TEST_PG_PORT is not set; skipping");
        return None;
    };
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let config = ConnectionConfig {
        name: "test".into(),
        engine: Engine::Postgres,
        host: var("DF_TEST_PG_HOST", "127.0.0.1"),
        host_addr: None,
        port: port.parse().expect("DF_TEST_PG_PORT is a port number"),
        database: var("DF_TEST_PG_DB", "postgres"),
        user: Some(var("DF_TEST_PG_USER", "postgres")),
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Vec::new(),
        trusted_certificate: None,
    };
    let password = var("DF_TEST_PG_PASSWORD", "postgres");
    Some(connect(&config, Some(&password)).await.expect("connects"))
}

/// Runs each statement with `{s}` replaced by a new schema, and returns its name.
async fn schema(session: &mut PgSession, name: &str, ddl: &[&str]) -> String {
    let schema = format!("df_it_{name}_{}", std::process::id());
    let drop = format!("drop schema if exists {schema} cascade");
    let create = format!("create schema {schema}");
    for statement in [drop.as_str(), create.as_str()].iter().chain(ddl) {
        session
            .execute(&statement.replace("{s}", &schema), 1)
            .await
            .expect("runs");
    }
    schema
}

async fn drop_schema(session: &mut PgSession, schema: &str) {
    session
        .execute(&format!("drop schema {schema} cascade"), 1)
        .await
        .expect("drops");
}

#[tokio::test]
async fn defines_a_table_by_what_recreates_it() {
    let Some(mut s) = session().await else { return };
    let schema = schema(
        &mut s,
        "recreate",
        &[
            "create table {s}.p (id int primary key)",
            "create table {s}.t (id serial primary key, always int generated always as identity (start 5 increment 2 maxvalue 90), \
             n int not null default 7 check (n > 0), twice int generated always as (n * 2) stored, \
             label text collate \"C\", p int references {s}.p on delete cascade, \
             loose serial, unique (label))",
            "alter table {s}.t alter column loose drop not null",
            "create index t_lower_idx on {s}.t (lower(label)) where n > 1",
            "create table {s}.parts (at date) partition by range (at)",
            "comment on table {s}.t is 'things'",
            "comment on column {s}.t.n is 'how many'",
            "comment on column {s}.t.label is 'the user''s\n\"label\"'",
        ],
    )
    .await;

    let table = s.table_definition(&schema, "t").await.unwrap().unwrap();
    let parts = s.table_definition(&schema, "parts").await.unwrap().unwrap();
    let missing = s.table_definition(&schema, "nothing").await.unwrap();
    drop_schema(&mut s, &schema).await;

    assert!(table.ordinary);
    assert_eq!(table.comment.as_deref(), Some("things"));
    let comments: Vec<Option<&str>> = table.columns.iter().map(|c| c.comment.as_deref()).collect();
    assert_eq!(comments[2], Some("how many"));
    assert_eq!(comments[4], Some("the user's\n\"label\""));
    assert_eq!(comments.iter().flatten().count(), 2);
    assert_eq!(parts.comment, None);
    assert!(!parts.ordinary);
    assert_eq!(missing, None);
    let defaults: Vec<&ColumnDefault> = table.columns.iter().map(|c| &c.default).collect();
    assert_eq!(
        defaults[..4],
        [
            &ColumnDefault::Identity { always: false },
            &ColumnDefault::Identity { always: true },
            &ColumnDefault::Expression("7".to_owned()),
            &ColumnDefault::Generated {
                expression: "(n * 2)".to_owned(),
                stored: true
            },
        ]
    );
    // A serial column is numbered by a sequence that is not an identity's.
    assert_eq!(table.columns[0].identity, None);
    assert_eq!(
        table.columns[1].identity,
        Some(IdentityOptions {
            start: 5,
            step: 2,
            bounds: Some((1, 90)),
        })
    );
    assert_eq!(
        table.columns[4].collation.as_deref(),
        Some("pg_catalog.\"C\"")
    );
    // A serial column that lost `not null` cannot become an identity column.
    assert!(matches!(defaults[6], ColumnDefault::Expression(e) if e.starts_with("nextval(")));
    let names: Vec<&str> = table.constraints.iter().map(|c| c.name.as_str()).collect();
    // A check written on a column is the table's too, and is listed once.
    assert_eq!(names, ["t_pkey", "t_label_key", "t_n_check", "t_p_fkey"]);
    assert!(table.columns.iter().all(|c| c.check.is_none()));
    assert_eq!(
        table.constraints[3].references,
        Some((schema.clone(), "p".to_owned()))
    );
    assert!(
        table.constraints[3]
            .definition
            .ends_with("ON DELETE CASCADE")
    );
    assert_eq!(table.indexes.len(), 1, "{:?}", table.indexes);
    assert!(!table.indexes[0].unique);
    let index = &table.indexes[0];
    assert_eq!(
        (
            index.schema.as_str(),
            index.table.as_str(),
            index.name.as_str()
        ),
        (schema.as_str(), "t", "t_lower_idx")
    );
    assert!(
        index.elements.contains("lower(label)"),
        "{}",
        index.elements
    );
}

#[tokio::test]
async fn reads_a_schema_as_it_reads_each_table() {
    let Some(mut s) = session().await else { return };
    let other = schema(&mut s, "bulk_other", &[]).await;
    let move_part = format!("alter table {{s}}.far set schema {other}");
    let own = schema(
        &mut s,
        "bulk",
        &[
            "create table {s}.parent (id int primary key)",
            "create table {s}.\"Odd \"\"Name\"\"\" (\"Id\" int generated always as identity (start 5 increment 2), \
             other int generated by default as identity, n int not null default 7 check (n > 0), \
             twice int generated always as (n * 2) stored, label text collate \"C\" unique, \
             parent int references {s}.parent on delete cascade)",
            "create table {s}.numbered (id serial primary key, loose serial)",
            "alter table {s}.numbered alter column loose drop not null",
            "create index odd_lower on {s}.\"Odd \"\"Name\"\"\" (lower(label), (n + 1) desc) where n > 1",
            "create unique index \"Odd index\" on {s}.\"Odd \"\"Name\"\"\" (n) include (label)",
            "create index parent_hash on {s}.parent using hash (id)",
            "comment on table {s}.parent is 'things'",
            "comment on column {s}.parent.id is 'the user''s \"id\"'",
            "comment on index {s}.odd_lower is 'lowered'",
            "create table {s}.empty ()",
            "create table {s}.parts (at date not null, n int default 1, primary key (at)) partition by range (at)",
            "create index on {s}.parts (n)",
            "create table {s}.near partition of {s}.parts (n default 2) \
             for values from ('2026-01-01') to ('2027-01-01') partition by list (at)",
            "create table {s}.nearer partition of {s}.near default",
            "create table {s}.far partition of {s}.parts for values from ('2027-01-01') to ('2028-01-01')",
            "create index far_own on {s}.far ((n + 1))",
            "comment on column {s}.far.n is 'its own'",
            &move_part,
            "create view {s}.v as select * from {s}.parent",
            "create materialized view {s}.m as select * from {s}.parent",
        ],
    )
    .await;

    let mut read = Vec::new();
    // The synthetic database's own schemas; empty on a server without them.
    for name in [&own, &other, "audit_log", "catalog", "perf", "sales"] {
        let mut one_by_one = Vec::new();
        for entry in s.list_schema(name).await.unwrap().tables {
            let definition = s.table_definition(name, &entry.name).await.unwrap();
            one_by_one.push((entry.name, definition.expect("is listed")));
        }
        read.push((s.table_definitions(name).await.unwrap(), one_by_one));
    }
    for schema in [&own, &other] {
        drop_schema(&mut s, schema).await;
    }

    for (at_once, one_by_one) in &read {
        assert_eq!(at_once, one_by_one);
    }
    let names = |index: usize| -> Vec<&str> {
        let (tables, _) = &read[index];
        tables.iter().map(|(name, _)| name.as_str()).collect()
    };
    // A partition is listed by itself only away from its parent's schema.
    assert_eq!(
        names(0),
        ["Odd \"Name\"", "empty", "numbered", "parent", "parts"]
    );
    assert_eq!(names(1), ["far"]);
}

#[tokio::test]
async fn defines_types_and_what_each_is_built_from() {
    let Some(mut s) = session().await else { return };
    let schema = schema(
        &mut s,
        "types",
        &[
            "create type {s}.mood as enum ('sad', 'happy')",
            "create domain {s}.code as text default 'a' not null check (value <> '')",
            "create type {s}.pair as (m {s}.mood, codes {s}.code[])",
            "create table {s}.rows_have_a_type_too (id int)",
        ],
    )
    .await;

    let types = s.type_definitions(&schema).await.unwrap();
    drop_schema(&mut s, &schema).await;

    let [code, mood, pair]: [TypeDefinition; 3] = types.try_into().expect("three types");
    assert_eq!((code.name.as_str(), mood.name.as_str()), ("code", "mood"));
    let TypeKind::Domain {
        base_type,
        default,
        not_null,
        checks,
        ..
    } = code.kind
    else {
        panic!("code is a domain")
    };
    assert_eq!(base_type, "text");
    assert_eq!(default.as_deref(), Some("'a'::text"));
    assert!(not_null);
    assert_eq!(checks[0].0, "code_check");
    assert_eq!(
        mood.kind,
        TypeKind::Enum {
            labels: vec!["sad".to_owned(), "happy".to_owned()]
        }
    );
    let mut used = pair.depends_on;
    used.sort();
    assert_eq!(used, ["code", "mood"]);
    let TypeKind::Composite { attributes } = pair.kind else {
        panic!("pair is composite")
    };
    assert_eq!(attributes[1].type_name, format!("{schema}.code[]"));
}

#[tokio::test]
async fn defines_the_sequences_that_no_column_definition_creates() {
    let Some(mut s) = session().await else { return };
    let schema = schema(
        &mut s,
        "seq",
        &[
            "create sequence {s}.\"Odd \"\"Name\"\"\" as smallint increment by -2 minvalue -50 \
             maxvalue 50 start with 10 cache 5 cycle",
            "comment on sequence {s}.\"Odd \"\"Name\"\"\" is 'the user''s'",
            "create sequence {s}.plain",
            "create table {s}.t (a serial, b bigserial, c int generated always as identity, \
             d int generated by default as identity, n bigint, loose serial)",
            "alter sequence {s}.plain owned by {s}.t.n",
            "alter table {s}.t alter column loose drop not null",
            // Owned by a serial column, but not the one its default reads.
            "create sequence {s}.spare owned by {s}.t.a",
        ],
    )
    .await;

    let sequences = s.sequence_definitions(&schema).await.unwrap();
    drop_schema(&mut s, &schema).await;

    let names: Vec<&str> = sequences.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Odd \"Name\"", "plain", "spare", "t_loose_seq"]);
    assert_eq!(
        sequences[0],
        SequenceDefinition {
            schema: schema.clone(),
            name: "Odd \"Name\"".to_owned(),
            data_type: "smallint".to_owned(),
            start: 10,
            increment: -2,
            min_value: -50,
            max_value: 50,
            cache: 5,
            cycle: true,
            comment: Some("the user's".to_owned()),
            owned_by: None,
        }
    );
    let owners: Vec<Option<(&str, &str)>> = sequences
        .iter()
        .map(|s| s.owned_by.as_ref().map(|(t, c)| (t.as_str(), c.as_str())))
        .collect();
    assert_eq!(
        owners,
        [
            None,
            Some(("t", "n")),
            Some(("t", "a")),
            Some(("t", "loose"))
        ]
    );
}

#[tokio::test]
async fn a_schema_has_no_character_set_of_its_own() {
    let Some(mut session) = session().await else {
        return;
    };
    assert_eq!(session.schema_defaults("public").await.unwrap(), None);
}
