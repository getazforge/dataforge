use super::*;

/// Each reference as `schema.table`, with the text its spans cover.
fn read(sql: &str) -> Vec<(String, String)> {
    table_references(sql)
        .into_iter()
        .map(|r| {
            let parts: Vec<&NamePart> = r.schema.iter().chain([&r.table]).collect();
            let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
            let texts: Vec<&str> = parts.iter().map(|p| &sql[p.span.clone()]).collect();
            (names.join("."), texts.join("."))
        })
        .collect()
}

fn names(sql: &str) -> Vec<String> {
    read(sql).into_iter().map(|(name, _)| name).collect()
}

#[test]
fn finds_the_tables_a_join_can_refer_to() {
    // `|` marks the caret; `None` when no join is being written there.
    let cases: &[(&str, Option<&str>)] = &[
        ("select * from s.a a join |", Some("s.a")),
        ("select * from s.a LEFT OUTER JOIN |", Some("s.a")),
        (
            "select * from s.a join s.b on a.x = b.x inner join |",
            Some("s.a s.b"),
        ),
        (
            "select * from s.a join s.b using (x) join |",
            Some("s.a s.b"),
        ),
        ("select * from s.z, s.a join |", Some("s.a")),
        ("select * from (select * from s.z) q join |", Some("")),
        (
            "select * from s.z where x in (select y from s.a join |)",
            Some("s.a"),
        ),
        (
            "select * from s.a join s.b on a.x is distinct from b.x join |",
            Some("s.a s.b"),
        ),
        ("delete from s.z using s.a join |", Some("s.a")),
        ("select * from s.z; select * from s.a join |", Some("s.a")),
        ("select * from s.a join| ", None),
        ("select * from s.a join s.b |", None),
        ("select * from s.a join -- |", None),
        ("select * from s.a |", None),
    ];
    for (marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let text = marked.replacen('|', "", 1);
        let tables = join_site(Dialect::Postgres, &text, caret).map(|site| {
            site.tables
                .iter()
                .filter_map(|r| Some(format!("{}.{}", r.schema.as_ref()?.name, r.table.name)))
                .collect::<Vec<_>>()
                .join(" ")
        });
        assert_eq!(tables.as_deref(), *expected, "{marked}");
    }
}

#[test]
fn tells_when_the_first_table_of_a_from_is_being_typed() {
    // `|` marks the caret.
    let cases = [
        ("select * from |", true),
        ("SELECT count(*) FROM\n|", true),
        ("delete from |", true),
        ("select (select 1), x from |", true),
        ("select * from s.a where x in (select y from |)", true),
        ("select * from| ", false),
        ("select * from s.a |", false),
        ("select * from -- |", false),
        ("select extract(year from |", false),
        ("select a is distinct from |", false),
        ("copy s.t from |", false),
        ("select 1; copy s.t from |", false),
    ];
    for (marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let sql = marked.replacen('|', "", 1);
        assert_eq!(
            from_site(Dialect::Postgres, &sql, caret),
            expected,
            "{marked}"
        );
    }
}

#[test]
fn a_join_site_lists_the_names_in_use_and_whether_on_is_allowed() {
    let sql = "select c.id from s.a o, (select 1) as \"Q\" cross join ";
    let site = join_site(Dialect::Postgres, sql, sql.len()).expect("a join is being written");
    assert!(!site.takes_on);
    assert!(site.names_in_use.contains(&"o".to_string()));
    assert!(site.names_in_use.contains(&"Q".to_string()));
    assert!(!site.names_in_use.contains(&"c".to_string()));
    let sql = "select * from s.a natural left outer join ";
    assert!(join_site(Dialect::Postgres, sql, sql.len()).is_some_and(|site| !site.takes_on));
}

#[test]
fn reads_the_names_and_their_ranges() {
    let cases: &[(&str, &[(&str, &str)])] = &[
        (
            "select * from catalog.categories;",
            &[("catalog.categories", "catalog.categories")],
        ),
        ("SELECT * FROM Categories", &[("categories", "Categories")]),
        (
            "select * from \"Sales\".\"a \"\"b\"\"\"",
            &[("Sales.a \"b\"", "\"Sales\".\"a \"\"b\"\"\"")],
        ),
        (
            "select * from catalog . /* c */ users",
            &[("catalog.users", "catalog.users")],
        ),
    ];
    for (sql, expected) in cases {
        let expected: Vec<(String, String)> = expected
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect();
        assert_eq!(read(sql), expected, "{sql}");
    }
}

#[test]
fn finds_every_table_and_nothing_else() {
    let cases: &[(&str, &[&str])] = &[
        (
            "select o.id from sales.orders as o left join sales.items i on i.order_id = o.id",
            &["sales.orders", "sales.items"],
        ),
        ("insert into s.t (a) values (1)", &["s.t"]),
        (
            "merge into s.t using s.u on true when matched then update set a = 1",
            &["s.t"],
        ),
        ("update only s.t set a = 1", &["s.t"]),
        ("delete from s.t where a = 1", &["s.t"]),
        (
            "with x as (select 1 from s.a) update s.b set c = 1 from s.d",
            &["s.a", "s.b"],
        ),
        ("explain analyze update s.t set a = 1", &["s.t"]),
        (
            "select (select max(a) from s.t), 1 from s.u",
            &["s.t", "s.u"],
        ),
        // Not tables.
        ("select 1 -- from s.t\n/* join s.u */", &[]),
        ("select 'from s.t', $$ join s.u $$", &[]),
        (
            "select extract(year from o.at), trim(both from o.name)",
            &[],
        ),
        ("select a is distinct from b.c", &[]),
        ("select * from s.f(1) join lateral g() on true", &[]),
        ("select * into s.copy", &[]),
        ("select 1 for update of t", &[]),
        (
            "insert into s.t values (1) on conflict do update set a = 1",
            &["s.t"],
        ),
        (
            "create table s.t (a int references s.u on update cascade)",
            &[],
        ),
        ("copy s.t from stdin", &[]),
        ("select * from db.s.t", &[]),
        // Several statements in one text.
        (
            "select * from s.a; copy s.b from stdin; select * from s.c",
            &["s.a", "s.c"],
        ),
    ];
    for (sql, expected) in cases {
        assert_eq!(names(sql), *expected, "{sql}");
    }
}

#[test]
fn keeps_the_alias_of_each_table() {
    let cases: &[(&str, &[Option<&str>])] = &[
        ("select c. from catalog.categories c", &[Some("c")]),
        ("select * from catalog.categories AS C", &[Some("C")]),
        (
            "select * from s.t \"The T\" where 1 = 1",
            &[Some("\"The T\"")],
        ),
        ("select * from s.t as \"x\", s.u", &[Some("\"x\""), None]),
        (
            "select * from s.t a left join s.u on a.id = 1",
            &[Some("a"), None],
        ),
        ("update s.t set a = 1", &[None]),
        ("update s.t x set a = 1", &[Some("x")]),
        ("insert into s.t as x (a) values (1)", &[Some("x")]),
        (
            "insert into s.t overriding system value values (1)",
            &[None],
        ),
        ("select * from s.t where a = 1", &[None]),
        ("select * from s.t as", &[None]),
        ("select * from s.t \"open", &[None]),
    ];
    for (sql, expected) in cases {
        let aliases: Vec<Option<&str>> = table_references(sql)
            .into_iter()
            .map(|r| r.alias.map(|alias| &sql[alias.span]))
            .collect();
        assert_eq!(aliases, *expected, "{sql}");
    }
}

#[test]
fn tells_the_word_before_the_dot_at_the_caret() {
    // `|` marks the caret.
    let cases = [
        ("select c.| from catalog.categories c", Some("c")),
        ("select * from t where T.|", Some("t")),
        ("select \"My T\".|", Some("My T")),
        ("select catalog.categories.|", Some("categories")),
        ("select c|. from t c", None),
        ("select c.na|me from t c", None),
        ("select c. |from t c", None),
        ("select c .| from t c", None),
        ("select c|", None),
        ("select .|", None),
        ("select 1.|", None),
        ("select 'c.|'", None),
        ("select 1 -- c.|", None),
        ("|", None),
    ];
    for (marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let sql = marked.replacen('|', "", 1);
        let name = qualifier_at(Dialect::Postgres, &sql, caret).map(|part| part.name);
        assert_eq!(name.as_deref(), expected, "{marked}");
    }
}

#[test]
fn counts_the_parts_of_the_name_at_the_caret() {
    // `|` marks the caret.
    let cases = [
        (Dialect::SqlServer, "select 1 from ord|ers", 1),
        (Dialect::SqlServer, "select 1 from dbo.ord|ers o", 2),
        (Dialect::SqlServer, "select 1 from d|bo.orders o", 2),
        (Dialect::SqlServer, "select a.x, b|.y, c.z", 2),
        (Dialect::SqlServer, "select 1 from other.dbo.ord|ers", 3),
        (
            Dialect::SqlServer,
            "select 1 from [other].[dbo].[ord|ers]",
            3,
        ),
        (Dialect::SqlServer, "select 1 from other . dbo . ord|ers", 3),
        (Dialect::SqlServer, "select 1 from other.d|bo.orders", 3),
        (Dialect::SqlServer, "select 1 from oth|er.dbo.orders", 3),
        (Dialect::SqlServer, "select 1 from other..ord|ers", 3),
        (Dialect::SqlServer, "select 1 from oth|er..orders", 3),
        (Dialect::SqlServer, "select 1 from srv.other.dbo.ord|ers", 4),
        (Dialect::Postgres, "select * from public.ord|ers", 2),
        (
            Dialect::Postgres,
            "select * from \"Shop\".public.ord|ers",
            3,
        ),
    ];
    for (dialect, marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let found = name_at(dialect, &marked.replacen('|', "", 1), caret);
        assert_eq!(found.map(|name| name.parts), Some(expected), "{marked}");
    }
}

#[test]
fn half_typed_text_names_nothing() {
    for sql in [
        "select * from ",
        "select * from\nwhere a = 1",
        "select * from catalog.",
        "select * from catalog.;",
        "select * from \"",
        "select * from \"cat",
        "select * from catalog.\"a\"\"",
        "select * from (",
        "insert into",
        "update",
        ")) select * from 'x",
    ] {
        assert_eq!(names(sql), Vec::<String>::new(), "{sql}");
    }
}

#[test]
fn reads_names_and_aliases_in_each_dialect() {
    let cases = [
        (
            Dialect::MySql,
            "select 1 from `my shop`.`Order Lines` L # it's\n join shop.Orders",
            "my shop.Order Lines L, shop.Orders -",
        ),
        // Words that end a table, and one that only PostgreSQL reserves.
        (
            Dialect::MySql,
            "select 1 from s.a force index (x) join s.b for update",
            "s.a -, s.b -",
        ),
        (Dialect::MySql, "select 1 from user u", "user u"),
        (
            Dialect::SqlServer,
            "select 1 from [dbo].[a]]b] as [x y] join \"dbo\".Orders o",
            "dbo.a]b x y, dbo.Orders o",
        ),
        (
            Dialect::SqlServer,
            "select 1 from dbo.a with (nolock) cross join dbo.b option (recompile)",
            "dbo.a -, dbo.b -",
        ),
    ];
    for (dialect, sql, expected) in cases {
        let found: Vec<String> = table_references_as(dialect, sql)
            .into_iter()
            .map(|r| {
                let schema = r.schema.map(|s| s.name + ".").unwrap_or_default();
                let alias = r.alias.map_or("-".to_owned(), |a| a.name);
                format!("{schema}{} {alias}", r.table.name)
            })
            .collect();
        assert_eq!(found.join(", "), expected, "{sql}");
    }
}

#[test]
fn calls_are_the_names_before_a_parenthesis() {
    let sql = "select f(1), s.\"G\" (x), count(*) from t where id in (1) and (a)";
    let calls: Vec<_> = calls(sql)
        .into_iter()
        .map(|call| {
            let schema = call.qualifier.map(|schema| schema.name);
            (schema, call.name.name)
        })
        .collect();
    assert_eq!(
        calls,
        [
            (None, "f".to_owned()),
            (Some("s".to_owned()), "G".to_owned()),
            (None, "count".to_owned()),
        ]
    );
}

#[test]
fn a_routines_body_is_what_its_dollar_quotes_hold() {
    for (sql, body) in [
        (
            "create function f() as $x$ select '$$' $x$",
            " select '$$' ",
        ),
        ("create function f() as $$select 1$$", "select 1"),
        (
            "create procedure p() select 'a'",
            "create procedure p() select 'a'",
        ),
    ] {
        assert_eq!(routine_body(sql), body);
    }
}

#[test]
fn a_column_site_has_the_tables_of_its_query() {
    use Dialect::{MySql, Postgres, SqlServer};
    const BOTH: Option<&str> = Some("orders o, customers c");
    // `|` marks the caret; `None` is a place with no column.
    let cases = [
        (
            Postgres,
            "select | from orders o join customers c on true",
            BOTH,
        ),
        (
            Postgres,
            "select o.id, | from orders o join customers c on true",
            BOTH,
        ),
        (
            Postgres,
            "select * from orders o join customers c on |",
            BOTH,
        ),
        (
            Postgres,
            "select * from orders o join customers c on o.id = |",
            BOTH,
        ),
        (Postgres, "select |", Some("")),
        (Postgres, "select | from orders as o, customers c", BOTH),
        (Postgres, "select * from orders where |", Some("orders -")),
        (
            Postgres,
            "select * from orders where a = 1 and |",
            Some("orders -"),
        ),
        (
            Postgres,
            "select * from orders group by |",
            Some("orders -"),
        ),
        (
            Postgres,
            "select * from orders group by a having count(|",
            Some("orders -"),
        ),
        (
            Postgres,
            "select * from orders order by a, |",
            Some("orders -"),
        ),
        (
            Postgres,
            "select sum(a) over (partition by |) from orders",
            Some("orders -"),
        ),
        (
            Postgres,
            "select extract(year from d) from orders where |",
            Some("orders -"),
        ),
        (Postgres, "delete from orders where |", Some("orders -")),
        // A subquery has its own tables, and so has what surrounds it.
        (Postgres, "select (select | from b) from a", Some("b -")),
        (Postgres, "select (select 1 from b), | from a", Some("a -")),
        (
            Postgres,
            "select * from a where x in (select | from b)",
            Some("b -"),
        ),
        (Postgres, "select | from (select x from b) d", Some("")),
        (
            Postgres,
            "select x from a union select | from b",
            Some("b -"),
        ),
        (
            Postgres,
            "select | from a union select x from b",
            Some("a -"),
        ),
        (
            Postgres,
            "with t as (select | from a) select * from t",
            Some("a -"),
        ),
        (
            Postgres,
            "with t as (select x from a) select | from t",
            Some("t -"),
        ),
        (Postgres, "insert into s.a (x) select | from b", Some("b -")),
        (
            Postgres,
            "select 1 from a; select | from b; select 1 from c",
            Some("b -"),
        ),
        (
            Postgres,
            "select | from \"Order Lines\" \"L\"",
            Some("Order Lines L"),
        ),
        (
            MySql,
            "select | from `Order Lines` l",
            Some("Order Lines l"),
        ),
        (
            SqlServer,
            "select top 5 id, | from [Order Lines] as l",
            Some("Order Lines l"),
        ),
        // Not where a column goes.
        (Postgres, "select| from a", None),
        (Postgres, "select * | from a", None),
        (Postgres, "select id | from a", None),
        (Postgres, "select * from a where id = 1 |", None),
        (Postgres, "select * from |", None),
        (Postgres, "select * from a, |", None),
        (Postgres, "select * from a join |", None),
        (Postgres, "select * from a limit |", None),
        (Postgres, "select a.| from a", None),
        (Postgres, "select x::| from a", None),
        (Postgres, "select '| from a", None),
        (Postgres, "select 'a,|' from a", None),
        (Postgres, "select 1, -- a, |\n from a", None),
        (Postgres, "insert into a (|", None),
        (Postgres, "update a set |", None),
    ];
    for (dialect, marked, expected) in cases {
        let caret = marked.find('|').expect("every case marks its caret");
        let sql = marked.replacen('|', "", 1);
        let found = column_site(dialect, &sql, caret).map(|tables| {
            let tables = tables.into_iter().map(|r| {
                let alias = r.alias.map_or("-".to_owned(), |a| a.name);
                format!("{} {alias}", r.table.name)
            });
            tables.collect::<Vec<_>>().join(", ")
        });
        assert_eq!(found.as_deref(), expected, "{dialect} {marked}");
    }
}

/// `marked` without its `|`, and where it was.
fn marked(marked: &str) -> (String, usize) {
    let caret = marked.find('|').expect("every case marks its caret");
    (marked.replacen('|', "", 1), caret)
}

#[test]
fn tells_when_a_table_to_write_is_being_typed() {
    use Dialect::{MySql, Postgres, SqlServer};
    use WriteSite::{Rows, Truncate};
    let cases = [
        (Postgres, "insert into |", Some(Rows)),
        (MySql, "insert into |", Some(Rows)),
        (SqlServer, "select 1; insert into |", Some(Rows)),
        (Postgres, "update |", Some(Rows)),
        (MySql, "explain update |", Some(Rows)),
        (SqlServer, "delete from |", Some(Rows)),
        (Postgres, "with a as (select 1) delete from |", Some(Rows)),
        (SqlServer, "merge into |", Some(Rows)),
        (Postgres, "truncate |", Some(Truncate)),
        (MySql, "truncate table |", Some(Truncate)),
        (SqlServer, "TRUNCATE TABLE |", Some(Truncate)),
        (Postgres, "select * from |", None),
        (Postgres, "select * into |", None),
        (Postgres, "select * from a for update |", None),
        (
            MySql,
            "insert into a values (1) on duplicate key update |",
            None,
        ),
        (Postgres, "create table |", None),
        (Postgres, "insert into|", None),
        (Postgres, "insert into a |", None),
        (Postgres, "-- update |", None),
    ];
    for (dialect, case, expected) in cases {
        let (sql, caret) = marked(case);
        assert_eq!(
            write_site(dialect, &sql, caret),
            expected,
            "{dialect} {case}"
        );
    }
}

#[test]
fn finds_the_table_whose_columns_an_insert_lists() {
    use Dialect::{MySql, Postgres, SqlServer};
    let cases = [
        (Postgres, "insert into orders (|", Some("- orders")),
        (
            Postgres,
            "insert into Shop.Orders(id, |",
            Some("shop orders"),
        ),
        (
            Postgres,
            "insert into orders (|) values (1)",
            Some("- orders"),
        ),
        (
            MySql,
            "insert into `my db`.`Order Lines` (a, b,|",
            Some("my db Order Lines"),
        ),
        (
            SqlServer,
            "insert into [dbo].[Orders] ([id], |",
            Some("dbo Orders"),
        ),
        (Postgres, "insert into orders |", None),
        (Postgres, "insert into orders (id |", None),
        (Postgres, "insert into orders (id) values (|", None),
        (Postgres, "insert into orders (id) select max(|", None),
        (SqlServer, "insert into db.dbo.orders (|", None),
        (Postgres, "create table orders (|", None),
        (Postgres, "select count(|", None),
        (Postgres, "insert into orders ( -- |", None),
    ];
    for (dialect, case, expected) in cases {
        let (sql, caret) = marked(case);
        let found = insert_columns_site(dialect, &sql, caret).map(|table| {
            let schema = table.schema.map_or("-".to_owned(), |s| s.name);
            format!("{schema} {}", table.table.name)
        });
        assert_eq!(found.as_deref(), expected, "{dialect} {case}");
    }
}

#[test]
fn tells_where_a_routine_can_be_called() {
    use Dialect::{MySql, Postgres, SqlServer};
    // The flags are (a procedure, an expression).
    let (procedure, expression, neither) = ((true, false), (false, true), (false, false));
    let cases = [
        (Postgres, "call |", procedure),
        (MySql, "select 1; CALL |", procedure),
        (SqlServer, "exec |", procedure),
        (SqlServer, "execute |", procedure),
        (Postgres, "exec |", neither),
        (SqlServer, "call |", neither),
        (Postgres, "select |", expression),
        (MySql, "select * from a where b = |", expression),
        (SqlServer, "select * from a order by |", expression),
        (Postgres, "insert into a values (|", expression),
        (Postgres, "insert into a (b, c) values (1, |", expression),
        (MySql, "insert into a values (1), (|", expression),
        (SqlServer, "update a set b = |", expression),
        (Postgres, "update a set b = 1, c = lower(d, |", expression),
        (Postgres, "update a set b = 1, |", neither),
        (Postgres, "insert into a values (1), |", neither),
        (Postgres, "insert into a (|", neither),
        (Postgres, "update a set |", neither),
        (Postgres, "select * from |", neither),
        (Postgres, "select * from a limit |", neither),
        (Postgres, "select 'a = |", neither),
    ];
    for (dialect, case, expected) in cases {
        let (sql, caret) = marked(case);
        let found = (
            call_site(dialect, &sql, caret),
            expression_site(dialect, &sql, caret),
        );
        assert_eq!(found, expected, "{dialect} {case}");
    }
}
