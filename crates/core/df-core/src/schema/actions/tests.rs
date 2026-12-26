use super::*;

fn table(name: &str) -> DbObject {
    DbObject::Table {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

fn view(name: &str) -> DbObject {
    DbObject::View {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

fn materialized_view(name: &str) -> DbObject {
    DbObject::MaterializedView {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

fn schema(name: &str) -> DbObject {
    DbObject::Schema {
        name: name.to_owned(),
    }
}

fn drop(object: DbObject, if_exists: bool, cascade: bool) -> ObjectAction {
    ObjectAction::Drop {
        object,
        if_exists,
        cascade,
    }
}

fn truncate(table: &str, restart_identity: bool) -> ObjectAction {
    ObjectAction::Truncate {
        schema: "main".to_owned(),
        table: table.to_owned(),
        restart_identity,
    }
}

fn rename(object: DbObject, new_name: &str) -> ObjectAction {
    ObjectAction::Rename {
        object,
        new_name: new_name.to_owned(),
    }
}

/// Each action with what PostgreSQL, SQLite and SQL Server are asked to run, or why
/// not.
#[test]
fn writes_each_action_in_the_engine_syntax() {
    let cases = [
        (
            drop(table("t"), false, false),
            "drop table main.t",
            Ok(r#"drop table "main"."t""#),
            Ok("drop table [main].[t]"),
        ),
        (
            drop(table("My \"T\""), true, false),
            r#"drop table if exists main."My ""T""""#,
            Ok(r#"drop table if exists "main"."My ""T""""#),
            Ok(r#"drop table if exists [main].[My "T"]"#),
        ),
        (
            drop(table("t"), false, true),
            "drop table main.t cascade",
            Err("`cascade` is not supported on SQLite"),
            Err("`cascade` is not supported on SQL Server"),
        ),
        (
            truncate("t", false),
            "truncate table main.t",
            Ok(r#"delete from "main"."t""#),
            Err("`keep identity` is not supported on SQL Server"),
        ),
        // Reserved by SQLite only.
        (
            truncate("index", false),
            "truncate table main.index",
            Ok(r#"delete from "main"."index""#),
            Err("`keep identity` is not supported on SQL Server"),
        ),
        (
            truncate("t", true),
            "truncate table main.t restart identity",
            Err("`restart identity` is not supported on SQLite"),
            Ok("truncate table [main].[t]"),
        ),
        (
            rename(table("t"), "u"),
            "alter table main.t rename to u",
            Ok(r#"alter table "main"."t" rename to "u""#),
            Ok("exec sp_rename N'[main].[t]', N'u', 'OBJECT'"),
        ),
        (
            rename(table("order"), "New Name"),
            r#"alter table main."order" rename to "New Name""#,
            Ok(r#"alter table "main"."order" rename to "New Name""#),
            Ok("exec sp_rename N'[main].[order]', N'New Name', 'OBJECT'"),
        ),
        (
            drop(view("My View"), true, false),
            r#"drop view if exists main."My View""#,
            Ok(r#"drop view if exists "main"."My View""#),
            Ok("drop view if exists [main].[My View]"),
        ),
        (
            drop(view("v"), false, true),
            "drop view main.v cascade",
            Err("`cascade` is not supported on SQLite"),
            Err("`cascade` is not supported on SQL Server"),
        ),
        (
            rename(view("v"), "w"),
            "alter view main.v rename to w",
            Err("`rename view` is not supported on SQLite"),
            Ok("exec sp_rename N'[main].[v]', N'w', 'OBJECT'"),
        ),
        (
            drop(materialized_view("m"), false, false),
            "drop materialized view main.m",
            Err("`drop materialized view` is not supported on SQLite"),
            Err("`drop materialized view` is not supported on SQL Server"),
        ),
        (
            rename(materialized_view("m"), "n"),
            "alter materialized view main.m rename to n",
            Err("`rename materialized view` is not supported on SQLite"),
            Err("`rename materialized view` is not supported on SQL Server"),
        ),
        (
            drop(schema("Sales"), true, false),
            r#"drop schema if exists "Sales""#,
            Err("`drop schema` is not supported on SQLite"),
            Ok("drop schema if exists [Sales]"),
        ),
        (
            drop(schema("Sales"), false, true),
            r#"drop schema "Sales" cascade"#,
            Err("`drop schema` is not supported on SQLite"),
            Err("`cascade` is not supported on SQL Server"),
        ),
        (
            rename(schema("s"), "New Name"),
            r#"alter schema s rename to "New Name""#,
            Err("`rename schema` is not supported on SQLite"),
            Err("`rename schema` is not supported on SQL Server"),
        ),
    ];
    let preview = |action: &ObjectAction, engine| {
        action
            .preview(engine)
            .map(|confirmation| confirmation.statement)
            .map_err(|error| error.to_string())
    };
    for (action, postgres, sqlite, sql_server) in cases {
        assert_eq!(preview(&action, Engine::Postgres), Ok(postgres.to_owned()));
        assert_eq!(
            preview(&action, Engine::Sqlite),
            sqlite.map(str::to_owned).map_err(str::to_owned)
        );
        assert_eq!(
            preview(&action, Engine::SqlServer),
            sql_server.map(str::to_owned).map_err(str::to_owned)
        );
    }
}

fn routine(kind: RoutineKind, name: &str, arguments: &str) -> DbObject {
    DbObject::Routine {
        schema: "main".to_owned(),
        name: name.to_owned(),
        kind,
        arguments: arguments.to_owned(),
    }
}

/// What each engine is asked to run, or the option it lacks.
fn written(action: &ObjectAction, engine: Engine) -> Result<String, &'static str> {
    match action.preview(engine) {
        Ok(confirmation) => Ok(confirmation.statement),
        Err(CoreError::UnsupportedOption { option, .. }) => Err(option),
        Err(error) => panic!("{error}"),
    }
}

/// Each routine action with what PostgreSQL, MySQL, SQL Server and SQLite are asked to
/// run, or what they lack.
#[test]
fn writes_each_routine_action_in_the_engine_syntax() {
    use RoutineKind::{Function, Procedure};
    let cases = [
        (
            drop(routine(Function, "f", "integer, text"), false, false),
            [
                Ok("drop function main.f(integer, text)"),
                Ok("drop function `main`.`f`"),
                Ok("drop function [main].[f]"),
                Err("drop routine"),
            ],
        ),
        (
            drop(routine(Procedure, "My P", ""), true, false),
            [
                Ok(r#"drop procedure if exists main."My P"()"#),
                Ok("drop procedure if exists `main`.`My P`"),
                Ok("drop procedure if exists [main].[My P]"),
                Err("drop routine"),
            ],
        ),
        (
            drop(routine(Function, "f", ""), false, true),
            [
                Ok("drop function main.f() cascade"),
                Err("cascade"),
                Err("cascade"),
                Err("drop routine"),
            ],
        ),
        (
            rename(routine(Function, "f", "integer"), "g"),
            [
                Ok("alter function main.f(integer) rename to g"),
                Err("rename routine"),
                Err("rename routine"),
                Err("rename routine"),
            ],
        ),
        (
            rename(routine(Procedure, "p", ""), "New Name"),
            [
                Ok(r#"alter procedure main.p() rename to "New Name""#),
                Err("rename routine"),
                Err("rename routine"),
                Err("rename routine"),
            ],
        ),
    ];
    let engines = [
        Engine::Postgres,
        Engine::MySql,
        Engine::SqlServer,
        Engine::Sqlite,
    ];
    for (action, expected) in cases {
        for (engine, expected) in engines.into_iter().zip(expected) {
            let expected = expected.map(str::to_owned);
            assert_eq!(written(&action, engine), expected, "{engine:?} {action:?}");
        }
    }
}
