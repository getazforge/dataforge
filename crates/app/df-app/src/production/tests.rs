use df_driver_api::Engine;

use super::may_write;

#[test]
fn only_what_surely_reads_is_not_a_write() {
    let reads = [
        "select * from orders",
        "with a as (select 1) select * from a",
        "explain select 1",
        "show tables; describe orders",
        "begin; commit",
        "select 'delete' as \"update\" -- insert",
        "",
    ];
    for sql in reads {
        assert!(!may_write(Engine::Postgres, sql), "{sql}");
    }
    let writes = [
        "update orders set total = 0",
        "select 1; delete from orders",
        "with gone as (delete from orders returning *) select * from gone",
        "explain analyze delete from orders",
        "select * into copy from orders",
        "call archive()",
        "exec archive",
        "replace into orders values (1)",
    ];
    for sql in writes {
        assert!(may_write(Engine::Postgres, sql), "{sql}");
    }
    // What hides the write is a comment to MySQL only.
    let hidden = "select 1 # ; delete from orders";
    assert!(!may_write(Engine::MySql, hidden));
    assert!(may_write(Engine::Postgres, hidden));
}
