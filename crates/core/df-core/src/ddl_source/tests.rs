use df_driver_api::{ColumnDefault, SslMode};
use forge_secrets::MemoryStore;

use super::*;
use crate::connection::{ConnectionProfile, Fixture, PasswordStorage, SavedProfile};
use df_driver_api::{ConnectionConfig, Engine};

fn saved(name: &str, ddl: Option<DdlSource>) -> SavedProfile {
    SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: name.to_owned(),
                engine: Engine::Postgres,
                host: String::new(),
                host_addr: None,
                port: 0,
                database: String::new(),
                user: None,
                read_only: false,
                ssl_mode: SslMode::Disable,
                properties: Vec::new(),
                trusted_certificate: None,
            },
            password: None,
            application_name: None,
            ssh: None,
            ddl,
        },
        storage: PasswordStorage::Never,
        ai_access: Default::default(),
    }
}

fn read(script: &str) -> DdlCatalog {
    DdlCatalog::read(&[script.to_owned()], DEFAULT_SCHEMA)
}

fn table(script: &str) -> DdlTable {
    let mut catalog = read(script);
    let schema = catalog.schemas.remove(DEFAULT_SCHEMA).expect("public");
    schema.tables.into_values().next().expect("a table")
}

#[test]
fn spells_types_as_the_server_prints_them() {
    let written = [
        ("int", "integer"),
        ("INT8", "bigint"),
        ("varchar(10)", "character varying(10)"),
        ("char", "character(1)"),
        ("decimal(8)", "numeric(8,0)"),
        ("numeric(8, 2)", "numeric(8,2)"),
        ("timestamptz(3)", "timestamp(3) with time zone"),
        ("timestamp", "timestamp without time zone"),
        ("double precision", "double precision"),
        ("text[][]", "text[]"),
        ("integer array", "integer[]"),
        ("pg_catalog.int4", "integer"),
        ("mood", "public.mood"),
        ("other.mood", "other.mood"),
    ];
    for (written, printed) in written {
        let found = table(&format!("create table t (c {written} not null)"));
        assert_eq!(found.definition.columns[0].type_name, printed, "{written}");
        assert_eq!(found.incomplete, None, "{written}");
    }
}

#[test]
fn reads_defaults_identities_and_serials() {
    let found = table(
        "create table t (a serial, b int generated always as identity (start 5), \
         c text default 'x, y' not null, d int default null, \
         e int generated always as (b * 2) stored)",
    );
    let defaults: Vec<_> = found
        .definition
        .columns
        .iter()
        .map(|c| (c.not_null, c.default.clone()))
        .collect();
    assert_eq!(
        defaults,
        [
            (true, ColumnDefault::Identity { always: false }),
            (true, ColumnDefault::Identity { always: true }),
            (true, ColumnDefault::Expression("'x, y'".to_owned())),
            (false, ColumnDefault::None),
            (
                false,
                ColumnDefault::Generated {
                    expression: "b * 2".to_owned(),
                    stored: true
                }
            ),
        ]
    );
}

#[test]
fn names_constraints_as_the_server_would_and_orders_them() {
    let found = table(
        "create table t (a int references u on delete cascade, b int, \
         check (b > 0), unique (b), primary key (a))",
    );
    let constraints: Vec<_> = found
        .definition
        .constraints
        .iter()
        .map(|c| (c.name.as_str(), c.definition.as_str()))
        .collect();
    assert_eq!(
        constraints,
        [
            ("t_pkey", "PRIMARY KEY (a)"),
            ("t_b_key", "UNIQUE (b)"),
            ("t_check", "CHECK (b > 0)"),
            (
                "t_a_fkey",
                "FOREIGN KEY (a) REFERENCES public.u on delete cascade"
            ),
        ]
    );
    assert!(found.definition.columns[0].not_null, "a primary key column");
}

#[test]
fn reads_indexes_and_constraints_written_before_their_table() {
    let found = table(
        "create unique index on public.t using btree (b); \
         alter table only t add constraint pk primary key (b); \
         create table t (b int)",
    );
    assert_eq!(found.definition.indexes[0].name, "t_b_idx");
    assert_eq!(found.definition.indexes[0].elements, "(b)");
    assert_eq!(found.keys[0].name, "pk");
    assert_eq!(found.incomplete, None);
}

#[test]
fn reports_what_it_does_not_read_instead_of_guessing() {
    for script in [
        "create table t (a int, like u)",
        "create table t (a int) partition by range (a)",
        "create table t (a int); alter table t drop column a",
        "create table t (a int, exclude using gist (a with =))",
    ] {
        assert!(table(script).incomplete.is_some(), "{script}");
    }
    let catalog = read(
        "set search_path to x; insert into t values (1); create view v as select 1; \
         create table c as select 1",
    );
    let skipped: Vec<_> = catalog.not_loaded.iter().map(|n| &n.object).collect();
    assert_eq!(skipped, ["create table c as…", "create view v as…"]);
}

#[tokio::test]
async fn a_saved_source_opens_without_a_server_and_reads_a_changed_file_again() {
    let fixture = Fixture::new("ddl-source");
    let file = fixture.directory.join("schema.sql");
    std::fs::create_dir_all(&fixture.directory).expect("the fixture's folder");
    std::fs::write(&file, "create table a (id int)").expect("written");
    let saved = saved(
        "ddl",
        Some(DdlSource {
            files: vec![file.clone()],
            mappings: Vec::new(),
        }),
    );
    let store = fixture.open();
    store.save(&saved, None).expect("saved");
    let loaded = store.load("ddl").expect("loaded");
    assert_eq!(loaded, saved);

    let mut session = crate::open_session(&loaded.profile, &MemoryStore::default())
        .await
        .expect("opened");
    let names = |objects: df_driver_api::SchemaObjects| -> Vec<String> {
        objects.tables.into_iter().map(|t| t.name).collect()
    };
    let listed = session.list_schema("public").await.expect("listed");
    assert_eq!(names(listed), ["a"]);
    std::fs::write(&file, "create table a (id int); create table b (id int)").expect("written");
    let listed = session.list_schema("public").await.expect("listed");
    assert_eq!(names(listed), ["a", "b"]);
    assert!(session.take_sent().is_empty());
}

#[test]
fn no_mapping_is_left_pointing_at_a_data_source_that_went_or_changed_name() {
    let fixture = Fixture::new("ddl-mappings");
    let store = fixture.open();
    store.save(&saved("live", None), None).expect("saved");
    let ddl = saved(
        "ddl",
        Some(DdlSource {
            files: Vec::new(),
            mappings: vec![DdlMapping {
                data_source: "live".to_owned(),
                schema: "public".to_owned(),
            }],
        }),
    );
    store.save(&ddl, None).expect("saved");
    let mapped = || -> Vec<String> {
        let source = store.load("ddl").expect("loaded").profile.ddl;
        let mappings = source.expect("a DDL source").mappings;
        mappings.into_iter().map(|m| m.data_source).collect()
    };

    let reference = forge_secrets::SecretRef::new("renamed");
    store.rename("live", "shop", reference).expect("renamed");
    assert_eq!(mapped(), ["shop"]);
    store.delete("shop").expect("deleted");
    assert!(mapped().is_empty());
}

#[test]
fn a_missing_file_is_named() {
    let source = DdlSource {
        files: vec!["no-such-file.sql".into()],
        mappings: Vec::new(),
    };
    let error = source.load(DEFAULT_SCHEMA).expect_err("no file");
    assert!(error.to_string().contains("no-such-file.sql"), "{error}");
}

#[test]
fn an_assistant_is_not_offered_a_source_without_a_server() {
    assert!(crate::ai::supports(&saved("shop", None).profile));
    let ddl = saved("files", Some(DdlSource::default()));
    assert!(!crate::ai::supports(&ddl.profile));
}
