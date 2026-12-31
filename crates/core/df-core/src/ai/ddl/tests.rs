use df_driver_api::{RoutineEntry, RoutineKind, SchemaObjects, SequenceDefinition};

use super::*;
use crate::test_session::Scripted;

fn session() -> Scripted {
    let routine = |arguments: &str| RoutineEntry {
        name: "f".to_owned(),
        kind: RoutineKind::Function,
        arguments: arguments.to_owned(),
    };
    Scripted {
        objects: SchemaObjects {
            routines: vec![routine("a integer"), routine("a text")],
            ..SchemaObjects::default()
        },
        sequences: vec![SequenceDefinition {
            schema: "s".to_owned(),
            name: "q".to_owned(),
            data_type: "bigint".to_owned(),
            start: 1,
            increment: 1,
            min_value: 1,
            max_value: i64::MAX,
            cache: 1,
            cycle: false,
            comment: Some("numbers".to_owned()),
            owned_by: Some(("t".to_owned(), "id".to_owned())),
        }],
        ..Scripted::default()
    }
}

#[tokio::test]
async fn a_sequence_comes_with_its_comment_and_its_owner() {
    let mut session = session();
    let ddl = script(&mut session, Engine::Postgres, Kind::Sequence, "s", "q").await;
    let ddl = ddl.unwrap();
    for statement in [
        "create sequence s.q",
        "comment on sequence s.q is 'numbers';",
        "alter sequence s.q owned by s.t.id;",
    ] {
        assert!(ddl.contains(statement), "{ddl}");
    }
    let ddl = script(&mut session, Engine::MariaDb, Kind::Sequence, "s", "q").await;
    assert!(ddl.unwrap().starts_with("create sequence `s`.`q`"));
    let missing = script(&mut session, Engine::Postgres, Kind::Sequence, "s", "none").await;
    assert_eq!(
        missing.unwrap_err().to_string(),
        "sequence s.none was not found"
    );
}

#[tokio::test]
async fn an_overloaded_routine_needs_its_arguments() {
    let mut session = session();
    let ambiguous = routine(&mut session, "s", "f").await;
    assert!(matches!(ambiguous, Err(AiError::Refused(_))));
    let missing = routine(&mut session, "s", "g").await.unwrap_err();
    assert_eq!(missing.to_string(), "routine s.g was not found");
    // Found, and then asked of a session that has no routine sources.
    let found = routine(&mut session, "s", "f(a text)").await.unwrap_err();
    assert_eq!(
        found.to_string(),
        "routine source are not supported by this driver"
    );
}

#[tokio::test]
async fn an_engine_without_a_script_says_so() {
    let table = script(&mut session(), Engine::SqlServer, Kind::Table, "s", "t").await;
    assert!(matches!(table, Err(AiError::NoDdl(Engine::SqlServer))));
    assert!(matches!(Kind::named("trigger"), Err(AiError::Refused(_))));
}
