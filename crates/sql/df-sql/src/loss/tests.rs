use super::losses;
use crate::Dialect::{self, MySql, Postgres, SqlServer, Sqlite};

const ALL: [Dialect; 4] = [Postgres, Sqlite, MySql, SqlServer];

fn told(dialect: Dialect, sql: &str) -> String {
    let losses = losses(dialect, sql);
    let told: Vec<_> = losses.iter().map(ToString::to_string).collect();
    told.join("; ")
}

fn check(dialects: &[Dialect], cases: &[(&str, &str)]) {
    for &dialect in dialects {
        for (sql, expected) in cases {
            assert_eq!(told(dialect, sql), *expected, "{dialect:?}: {sql}");
        }
    }
}

#[test]
fn a_statement_with_its_own_where_takes_nothing_away() {
    check(
        &ALL,
        &[
            ("update person set a = 1 where id = 1", ""),
            ("DELETE FROM person WHERE id = 1", ""),
            ("update p set a = (select 1 from b) where id = 1", ""),
            ("select * from person", ""),
            ("select 1 from t for update", ""),
            ("insert into t select * from u", ""),
            ("alter table t drop column c", ""),
            (
                "create table t (a int references u (a) on delete cascade)",
                "",
            ),
            (
                "create table t (a int references u (a) on update set null)",
                "",
            ),
            ("grant select, update on t to u", ""),
            ("", ""),
            ("update", ""),
            ("delete from", ""),
            ("drop table", ""),
        ],
    );
}

#[test]
fn a_where_elsewhere_does_not_count() {
    let update = "Update every row of person";
    let delete = "Delete every row of person";
    check(
        &ALL,
        &[
            ("update person set a = 1", update),
            ("UPDATE Person SET a = 1", "Update every row of Person"),
            ("update person set a = 'x where y'", update),
            ("update person set a = 1 -- where id = 1", update),
            ("update person set a = 1 /* where id = 1 */", update),
            (
                "update person set a = (select b from c where c.id = 1)",
                update,
            ),
            ("update person set \"where\" = 1", update),
            ("delete from person", delete),
            ("/* all */ delete from person;", delete),
            ("delete from shop.person", "Delete every row of shop.person"),
            (
                "with old as (select 1 from t where a = 1) delete from person",
                delete,
            ),
            (
                "with a as (select 1), b as (select 2 from a where 1 = 1) update person set a = 1",
                update,
            ),
        ],
    );
}

#[test]
fn whole_objects_are_named() {
    check(
        &ALL,
        &[
            ("truncate table person", "Delete every row of person"),
            ("drop table person", "Drop table person"),
            (
                "drop table if exists a.b, c",
                "Drop table a.b; Drop table c",
            ),
            ("drop schema shop", "Drop schema shop"),
            ("drop view if exists a.v", "Drop view a.v"),
            ("drop index i", "Drop index i"),
            ("drop function f(int)", "Drop function f"),
            ("drop database if exists shop", "Drop database shop"),
        ],
    );
    let losses = losses(Postgres, "drop table \"Sales\".\"My \"\"T\"\"\" cascade");
    assert_eq!(losses[0].object(), "My \"T\"");
    assert!(losses[0].is_whole());
}

#[test]
fn postgres() {
    check(
        &[Postgres],
        &[
            (
                "with gone as (delete from person returning *) select * from gone where a = 1",
                "Delete every row of person",
            ),
            (
                "with gone as (delete from person where a = 1 returning *) select * from gone",
                "",
            ),
            (
                "with a as (delete from b) update c set x = 1",
                "Delete every row of b; Update every row of c",
            ),
            ("delete from only person", "Delete every row of person"),
            ("delete from only (person)", "Delete every row of person"),
            ("delete from person using b", "Delete every row of person"),
            (
                "update person p set a = 1 from b",
                "Update every row of person",
            ),
            (
                "truncate only a, b * restart identity",
                "Delete every row of a; Delete every row of b",
            ),
            (
                "update person set a = $$ where $$",
                "Update every row of person",
            ),
            ("drop materialized view v", "Drop view v"),
            ("drop index concurrently i", "Drop index i"),
            ("explain delete from person", ""),
            ("explain (costs off) delete from person", ""),
            (
                "explain analyze verbose delete from person",
                "Delete every row of person",
            ),
            (
                "explain (analyze) update person set a = 1",
                "Update every row of person",
            ),
            ("prepare p as delete from person", ""),
            (
                "insert into a values (1) on conflict (a) do update set a = 2",
                "",
            ),
            (
                "with n as (select 1) insert into a select * from n on conflict (a) do update set a = 2",
                "",
            ),
            (
                "merge into a using b on a.id = b.id when matched then delete",
                "",
            ),
            ("create table t (update int, delete text)", ""),
            (
                "create function f() returns void begin atomic delete from t; end",
                "",
            ),
            (
                "create rule r as on insert to t do (delete from u; select 1)",
                "",
            ),
        ],
    );
}

#[test]
fn mysql() {
    check(
        &[MySql],
        &[
            (
                "delete from person limit 10",
                "Delete arbitrary rows of person",
            ),
            (
                "update person set a = 1 order by a limit 1",
                "Update arbitrary rows of person",
            ),
            (
                "delete from person # where id = 1",
                "Delete every row of person",
            ),
            (
                "update person set a = 'it\\'s where'",
                "Update every row of person",
            ),
            (
                "update `shop`.`person` set `where` = 1",
                "Update every row of shop.person",
            ),
            (
                "update low_priority ignore person set a = 1",
                "Update every row of person",
            ),
            (
                "delete p from person as p join b on p.id = b.id",
                "Delete every row of person",
            ),
            (
                "delete p.* from person p join b on p.id = b.id where b.x = 1",
                "",
            ),
            ("truncate person", "Delete every row of person"),
            ("drop temporary table t", "Drop table t"),
            (
                "create trigger x after insert on a for each row delete from b",
                "",
            ),
        ],
    );
}

#[test]
fn sql_server() {
    check(
        &[SqlServer],
        &[
            (
                "update p set a = 1 from person p",
                "Update every row of person",
            ),
            (
                "update p set a = b.a from dbo.person as p join b on b.id = p.id",
                "Update every row of dbo.person",
            ),
            ("update p set a = 1 from person p where p.id = 1", ""),
            ("delete person", "Delete every row of person"),
            (
                "delete top (10) percent from person",
                "Delete arbitrary rows of person",
            ),
            (
                "update [person] set [where] = 1",
                "Update every row of person",
            ),
            ("delete from shop..#t", "Delete every row of shop.#t"),
            ("delete from @t", "Delete every row of @t"),
            // Nothing has to end a statement.
            (
                "update a set x = 1 delete from b where y = 1",
                "Update every row of a",
            ),
            (
                "update a set x = 1 where y = 1 delete b select 1 where 1 = 1",
                "Delete every row of b",
            ),
            (
                "set nocount on delete from person",
                "Delete every row of person",
            ),
            ("if 1 = 1 begin drop table a end", "Drop table a"),
            ("update statistics person", ""),
            ("create or alter procedure p as delete from person", ""),
            (
                "merge a using b on a.id = b.id when matched then update set x = 1 when not matched by source then delete;",
                "",
            ),
        ],
    );
}
