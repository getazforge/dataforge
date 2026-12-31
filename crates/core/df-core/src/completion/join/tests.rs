use df_sql::Dialect::{self, MySql, Postgres, SqlServer};
use df_sql::references::join_site;

use super::*;

/// `schema.table` with its foreign keys as `(columns, referenced table, columns)`.
fn table(name: &str, keys: &[(&[&str], &str, &[&str])]) -> Table {
    let (schema, name) = name.split_once('.').expect("qualified");
    let owned = |columns: &[&str]| columns.iter().map(|c| c.to_string()).collect();
    Table {
        schema: schema.into(),
        name: name.into(),
        foreign_keys: keys
            .iter()
            .map(|(columns, referenced, referenced_columns)| {
                let (schema, table) = referenced.split_once('.').expect("qualified");
                ForeignKey {
                    name: "fk".into(),
                    columns: owned(columns),
                    referenced_schema: schema.into(),
                    referenced_table: table.into(),
                    referenced_columns: owned(referenced_columns),
                }
            })
            .collect(),
    }
}

fn shop() -> Vec<Table> {
    vec![
        table("s.customers", &[]),
        table(
            "s.line_notes",
            &[(
                &["order_id", "line_no"],
                "s.order_lines",
                &["order_id", "no"],
            )],
        ),
        table("s.order_lines", &[(&["order_id"], "s.orders", &["id"])]),
        table("s.orders", &[(&["customer_id"], "s.customers", &["id"])]),
        table("s.settings", &[]),
    ]
}

#[test]
fn offers_joins_before_the_other_tables() {
    // What the query has, the joins offered, then the plain tables.
    let cases: &[(&str, &[&str], &str)] = &[
        (
            "select * from s.orders o join ",
            &[
                "s.customers c on o.customer_id = c.id",
                "s.order_lines o1 on o.id = o1.order_id",
            ],
            "line_notes orders settings",
        ),
        (
            "select * from s.customers left join ",
            &["s.orders o on s.customers.id = o.customer_id"],
            "customers line_notes order_lines settings",
        ),
        (
            "select c.name from s.order_lines l inner join ",
            &[
                "s.orders o on l.order_id = o.id",
                "s.line_notes l1 on l.order_id = l1.order_id and l.no = l1.line_no",
            ],
            "customers order_lines settings",
        ),
        // Two tables: the one not yet joined comes first.
        (
            "select * from s.orders o join s.customers c on o.customer_id = c.id join ",
            &[
                "s.order_lines o1 on o.id = o1.order_id",
                "s.customers c1 on o.customer_id = c1.id",
                "s.orders o1 on c.id = o1.customer_id",
            ],
            "line_notes settings",
        ),
        (
            "select * from s.settings join ",
            &[],
            "customers line_notes order_lines orders settings",
        ),
        (
            "select * from s.orders o cross join ",
            &[],
            "customers line_notes order_lines orders settings",
        ),
    ];
    let tables = shop();
    for (sql, joins, others) in cases {
        let site = join_site(Postgres, sql, sql.len()).expect("a join is being written");
        let suggestions = offer(Postgres, &site, sql, None, &tables);
        let (joined, plain): (Vec<_>, Vec<_>) = suggestions
            .iter()
            .partition(|s| s.kind == SuggestionKind::Join);
        let inserts: Vec<&str> = joined.iter().map(|s| s.insert.as_str()).collect();
        let names: Vec<&str> = plain.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(&inserts, joins, "{sql}");
        assert_eq!(names.join(" "), *others, "{sql}");
        let joins_first = suggestions[..joined.len()]
            .iter()
            .all(|s| s.kind == SuggestionKind::Join);
        assert!(joins_first, "{sql}");
    }
}

#[test]
fn quotes_names_that_need_it() {
    let tables = [
        table("S.Order", &[(&["User"], "S.user", &["Id"])]),
        table("S.user", &[]),
    ];
    let sql = "select * from \"S\".\"Order\" \"O\" join ";
    let site = join_site(Postgres, sql, sql.len()).expect("a join is being written");
    assert_eq!(
        offer(Postgres, &site, sql, None, &tables)[0].insert,
        "\"S\".\"user\" u on \"O\".\"User\" = u.\"Id\""
    );
}

#[test]
fn ranks_the_current_schema_first() {
    let tables = [
        table("a.items", &[(&["order_id"], "a.orders", &["id"])]),
        table("a.orders", &[]),
        table("b.items", &[(&["order_id"], "a.orders", &["id"])]),
        table("b.orders", &[]),
    ];
    // The current schema, then what is offered, joins first.
    let cases = [
        (None, "a.items b.items a.orders b.orders"),
        (Some("a"), "a.items b.items a.orders b.orders"),
        (Some("b"), "b.items a.items b.orders a.orders"),
    ];
    let sql = "select * from a.orders o join ";
    let site = join_site(Postgres, sql, sql.len()).expect("a join is being written");
    for (current, expected) in cases {
        let offered: Vec<String> = offer(Postgres, &site, sql, current, &tables)
            .iter()
            .filter_map(|s| s.insert.split_whitespace().next().map(str::to_owned))
            .collect();
        assert_eq!(offered.join(" "), expected, "{current:?}");
    }
}

#[test]
fn joins_from_tables_written_without_their_schema() {
    let tables = [
        table("s.Order Lines", &[(&["order_id"], "s.orders", &["id"])]),
        table("s.customers", &[]),
        table("s.orders", &[(&["customer_id"], "s.customers", &["id"])]),
        table("t.payments", &[(&["order_id"], "s.orders", &["id"])]),
    ];
    let lines = "s.\"Order Lines\" o1 on o.id = o1.order_id";
    let payments = "t.payments p on o.id = p.order_id";
    // The current schema, what the query has, then the joins offered.
    let cases: &[(Option<&str>, &str, &[&str])] = &[
        (
            Some("s"),
            "select * from orders o join ",
            &["s.customers c on o.customer_id = c.id", lines, payments],
        ),
        (
            Some("s"),
            "select * from customers join ",
            &["s.orders o on customers.id = o.customer_id"],
        ),
        (
            Some("s"),
            "select * from \"Order Lines\" join ",
            &["s.orders o on \"Order Lines\".order_id = o.id"],
        ),
        // Written with and without the schema.
        (
            Some("s"),
            "select * from orders o join t.payments p on true join ",
            &[
                "s.customers c on o.customer_id = c.id",
                lines,
                "s.orders o1 on p.order_id = o1.id",
                "t.payments p1 on o.id = p1.order_id",
            ],
        ),
        // Not in the current schema, though another one has it.
        (Some("s"), "select * from payments join ", &[]),
        (
            Some("s"),
            "with orders as (select 1) select * from orders o join ",
            &[],
        ),
        (None, "select * from orders o join ", &[]),
    ];
    for (current, sql, expected) in cases {
        let site = join_site(Postgres, sql, sql.len()).expect("a join is being written");
        let joins: Vec<String> = offer(Postgres, &site, sql, *current, &tables)
            .into_iter()
            .filter(|s| s.kind == SuggestionKind::Join)
            .map(|s| s.insert)
            .collect();
        assert_eq!(&joins, expected, "{current:?} {sql}");
    }
}

#[test]
fn mysql_joins_a_table_of_the_current_database_without_naming_it() {
    let tables = [
        table("s.orders", &[(&["customer_id"], "s.customers", &["id"])]),
        table("s.customers", &[]),
        table("s.rank", &[]),
    ];
    let sql = "select * from orders o join ";
    let site = join_site(MySql, sql, sql.len()).expect("a join is being written");
    let offered: Vec<String> = offer(MySql, &site, sql, Some("s"), &tables)
        .into_iter()
        .map(|s| s.insert)
        .collect();
    assert_eq!(
        offered,
        ["customers c on o.customer_id = c.id", "orders", "`rank`"]
    );
}

#[test]
fn writes_joins_by_the_rules_of_each_dialect() {
    let tables = [
        table("s.Order Lines", &[(&["order"], "s.Orders", &["Id"])]),
        table("s.Orders", &[]),
    ];
    // What the query has, then the join offered.
    let cases: [(Dialect, &str, &str); 4] = [
        (
            MySql,
            "select * from s.Orders x join ",
            "s.`Order Lines` o on x.Id = o.`order`",
        ),
        // The name in another case, and an alias that only differs in case from the new one.
        (
            MySql,
            "select O.a from s.orders O join ",
            "s.`Order Lines` o1 on O.Id = o1.`order`",
        ),
        (
            SqlServer,
            "select * from s.[ORDER LINES] join ",
            "s.Orders o on s.[Order Lines].[order] = o.Id",
        ),
        (
            SqlServer,
            "select * from \"s\".[Orders] as [my o] join ",
            "s.[Order Lines] o on [my o].Id = o.[order]",
        ),
    ];
    for (dialect, sql, expected) in cases {
        let site = join_site(dialect, sql, sql.len()).expect("a join is being written");
        let offered = offer(dialect, &site, sql, None, &tables);
        assert_eq!(offered[0].insert, expected, "{dialect} {sql}");
    }
}
