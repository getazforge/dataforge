use super::*;

const ENGINES: [Engine; 5] = [
    Engine::Postgres,
    Engine::MySql,
    Engine::MariaDb,
    Engine::Sqlite,
    Engine::SqlServer,
];

fn passes(engine: Engine, sql: &str) -> bool {
    statement(engine, sql).is_ok()
}

#[test]
fn a_read_passes_without_its_semicolon() {
    for engine in ENGINES {
        for sql in [
            "select 1",
            " -- the orders\n select * from orders ; ",
            "with a as (select 1 x) select x from a",
            "(select 1) union (select 2)",
            "select ';', 'delete into' as note /* ; into */",
        ] {
            assert!(passes(engine, sql), "{engine}: {sql}");
        }
        assert_eq!(statement(engine, "select 1;").ok(), Some("select 1"));
    }
}

#[test]
fn a_write_and_more_than_one_statement_are_refused_everywhere() {
    for engine in ENGINES {
        for sql in [
            "",
            " ; ",
            "insert into t values (1)",
            "update t set a = 1",
            "delete from t",
            "drop table t",
            "create table t (a int)",
            "truncate table t",
            "select 1; delete from t",
            "commit; delete from t",
            "commit",
            "rollback",
            "begin",
            "set transaction read write",
            "select * into copy from t",
            "call p()",
            "do $$ begin end $$",
            "explain analyze delete from t",
            "attach database 'x' as y",
            "pragma query_only = off",
        ] {
            assert!(!passes(engine, sql), "{engine}: {sql}");
        }
    }
}

#[test]
fn mysql_is_read_with_its_own_comments_and_strings() {
    for engine in [Engine::MySql, Engine::MariaDb] {
        for sql in [
            "select 1 /*! into outfile '/tmp/x' */",
            "select 1 /*M!100100 , sleep(1) */",
            "select 'a\\'; delete from t; -- '",
            "select * from t into outfile '/tmp/x'",
            "select * from t into dumpfile '/tmp/x'",
            "select nextval(s)",
            "select next value for s",
        ] {
            let kept = statement(engine, sql);
            // The third is one string to MySQL, so it is one statement.
            assert_eq!(kept.is_ok(), sql.starts_with("select 'a"), "{sql}");
        }
    }
}

#[test]
fn sql_server_takes_no_second_statement_without_a_semicolon() {
    for sql in [
        "select 1 delete from t",
        "select 1 commit",
        "select 1 commit delete from t",
        "select 1 exec p",
        "select 1 drop table t",
        "select 1 set implicit_transactions off",
        "select 1 disable trigger x on t",
        "with a as (select 1 x) delete from a",
        "with a as (select 1 x) update a set x = 2",
        "select * from openquery(other, 'select 1')",
        "select next value for s",
        "sp_help",
    ] {
        assert!(!passes(Engine::SqlServer, sql), "{sql}");
    }
    for sql in [
        "select [update], \"delete\" from [drop]",
        "select * from t order by a offset 1 rows fetch next 2 rows only",
        "select case when a = 1 then 'x' end from t",
    ] {
        assert!(passes(Engine::SqlServer, sql), "{sql}");
    }
}
