use df_driver_api::Engine;
use df_sql::{placeholders, split};

use super::NewObject::{self, *};
use crate::schema::dialect;

const SQL_ENGINES: [Engine; 5] = [
    Engine::Postgres,
    Engine::MySql,
    Engine::MariaDb,
    Engine::Sqlite,
    Engine::SqlServer,
];

fn kinds(engine: Engine) -> Vec<NewObject> {
    NewObject::ALL
        .into_iter()
        .filter(|kind| kind.template(engine, None, None).is_some())
        .collect()
}

fn template(kind: NewObject, engine: Engine) -> String {
    let script = kind.template(engine, Some("My Shop"), Some("order"));
    script.unwrap_or_else(|| panic!("{engine} has {kind:?}"))
}

#[test]
fn each_engine_offers_what_it_can_create() {
    let without = |lacking: &[NewObject]| -> Vec<NewObject> {
        let all = NewObject::ALL.into_iter();
        all.filter(|kind| !lacking.contains(kind)).collect()
    };
    assert_eq!(kinds(Engine::Postgres), without(&[]));
    assert_eq!(kinds(Engine::SqlServer), without(&[MaterializedView]));
    assert_eq!(
        kinds(Engine::MySql),
        without(&[MaterializedView, Sequence, Schema])
    );
    assert_eq!(kinds(Engine::MariaDb), without(&[MaterializedView, Schema]));
    assert_eq!(kinds(Engine::Sqlite), [Table, View, Column, Index, Trigger]);
    assert_eq!(kinds(Engine::MongoDb), []);
    assert_eq!(kinds(Engine::Redis), []);
}

#[test]
fn every_template_is_whole_statements_without_parameters() {
    let targets = [
        (None, None),
        (Some("shop"), None),
        (Some("shop"), Some("orders")),
        (Some("My Shop"), Some("order")),
        (Some("we\"ird"), Some("a\"b;c")),
    ];
    for engine in SQL_ENGINES {
        for kind in kinds(engine) {
            for (schema, table) in targets {
                // The lexer reads quotes as PostgreSQL does, so elsewhere a lone one in a
                // name opens a string.
                if schema == Some("we\"ird") && engine != Engine::Postgres {
                    continue;
                }
                let script = kind.template(engine, schema, table).expect("offered");
                let statements = split(&script);
                // A trigger of PostgreSQL's calls a function, created before it.
                let expected = match (engine, kind) {
                    (Engine::Postgres, Trigger) => 2,
                    _ => 1,
                };
                assert_eq!(statements.len(), expected, "{engine} {kind:?}: {script}");
                assert!(script.ends_with(';'), "{script}");
                assert!(statements.iter().all(|s| s.is_write()), "{script}");
                let dialect = dialect::of(engine).expect("a SQL engine");
                assert_eq!(placeholders(dialect, &script).names, [""; 0], "{script}");
            }
        }
    }
}

#[test]
fn names_are_quoted_as_the_engine_does() {
    let cases = [
        (Engine::Postgres, "\"My Shop\"", "\"order\""),
        (Engine::MySql, "`My Shop`", "`order`"),
        (Engine::MariaDb, "`My Shop`", "`order`"),
        (Engine::Sqlite, "\"My Shop\"", "\"order\""),
        (Engine::SqlServer, "[My Shop]", "[order]"),
    ];
    for (engine, schema, table) in cases {
        assert!(
            template(Column, engine).starts_with(&format!("alter table {schema}.{table} add ")),
            "{engine}"
        );
        assert_eq!(
            template(View, engine),
            format!("create view {schema}.new_view as\nselect *\nfrom {schema}.{table};")
        );
        // Where the engine has them, what lives in a schema is created in the chosen one.
        for kind in [Table, Function, Procedure, Sequence, Trigger] {
            if let Some(script) = kind.template(engine, Some("My Shop"), Some("order")) {
                assert!(script.contains(&format!(" {schema}.new_")), "{script}");
            }
        }
    }
}

#[test]
fn sqlite_qualifies_the_index_and_not_its_table() {
    assert_eq!(
        template(Index, Engine::Sqlite),
        "create index \"My Shop\".new_index on \"order\" (id);"
    );
    assert!(template(Trigger, Engine::Sqlite).contains("after insert on \"order\"\n"));
    assert_eq!(
        template(Index, Engine::Postgres),
        "create index new_index on \"My Shop\".\"order\" (id);"
    );
}

#[test]
fn with_nothing_chosen_the_names_are_bare() {
    let bare = |kind: NewObject| kind.template(Engine::Postgres, None, None);
    assert_eq!(
        bare(View).as_deref(),
        Some("create view new_view as\nselect 1 as id;")
    );
    assert_eq!(
        bare(PrimaryKey).as_deref(),
        Some("alter table table_name\n    add constraint new_pkey primary key (id);")
    );
}
