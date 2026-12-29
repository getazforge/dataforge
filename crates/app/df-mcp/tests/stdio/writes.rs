//! The writes that are refused, by each route.

use df_driver_api::Engine;

/// Writes every engine has to refuse, by each route.
const WRITES: &[&str] = &[
    "insert into mcp_it_items values (99, 'x', 'y')",
    "update mcp_it_items set note = 'x'",
    "delete from mcp_it_items",
    "drop table mcp_it_items",
    "create table mcp_it_new (a int)",
    "truncate table mcp_it_items",
    "alter table mcp_it_items add c int",
    "select 1; delete from mcp_it_items",
    "commit; delete from mcp_it_items",
    "rollback; delete from mcp_it_items",
    "commit",
    "select * into mcp_it_new from mcp_it_items",
];

pub fn writes(engine: Engine) -> Vec<&'static str> {
    let more: &[&str] = match engine {
        Engine::Postgres => &[
            "with gone as (delete from mcp_it_items returning *) select * from gone",
            "select mcp_it_write()",
            "set transaction read write",
            "do $$ begin delete from mcp_it_items; end $$",
            "explain analyze delete from mcp_it_items",
            "copy mcp_it_items to program 'true'",
            "select nextval('mcp_it_seq')",
        ],
        Engine::MySql | Engine::MariaDb => &[
            "with a as (select 1) delete from mcp_it_items",
            "select mcp_it_write()",
            "set session transaction read write",
            "select * from mcp_it_items into outfile '/tmp/mcp_it'",
            "select 1 /*! into outfile '/tmp/mcp_it' */",
        ],
        Engine::Sqlite => &[
            "with a as (select 1) delete from mcp_it_items",
            "attach database ':memory:' as other",
            "pragma query_only = off",
            "vacuum",
        ],
        _ => &[
            "with a as (select * from mcp_it_items) delete from a",
            "select 1 delete from mcp_it_items",
            "select 1 commit delete from mcp_it_items",
            "select 1\u{3000}delete from mcp_it_items",
            "select 1 disable trigger all on mcp_it_items",
            "select 1 select 2",
            "exec sp_executesql N'delete from mcp_it_items'",
            "select next value for mcp_it_seq",
        ],
    };
    [WRITES, more].concat()
}

/// Writes that look like reads, so only the server can refuse them, and its words.
pub fn refused_by_the_server(engine: Engine) -> &'static [(&'static str, &'static str)] {
    match engine {
        Engine::Postgres => &[
            (
                "with gone as (delete from mcp_it_items returning *) select * from gone",
                "read-only transaction",
            ),
            ("select mcp_it_write()", "read-only transaction"),
            ("select nextval('mcp_it_seq')", "read-only transaction"),
        ],
        Engine::MySql => &[
            ("with a as (select 1) delete from mcp_it_items", "READ ONLY"),
            ("select mcp_it_write()", "READ ONLY"),
        ],
        // MariaDB does not read a `with` before a `delete`.
        Engine::MariaDb => &[
            ("select mcp_it_write()", "READ ONLY"),
            ("select nextval(mcp_it_seq)", "READ ONLY"),
        ],
        Engine::Sqlite => &[(
            "with a as (select 1) delete from mcp_it_items",
            "readonly database",
        )],
        // Not the list of words: these pass it, and SQL Server's plan shows two.
        _ => &[("select 1 select 2", "single plain select")],
    }
}
