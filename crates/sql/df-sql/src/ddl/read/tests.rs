use super::*;

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn reads_the_columns_of_each_engine_s_keys() {
    type Names<'a> = &'a [&'a str];
    let cases: [(Dialect, &str, Names, Names, bool); 7] = [
        (Dialect::Postgres, "PRIMARY KEY (id)", &["id"], &[], true),
        (
            Dialect::Postgres,
            "FOREIGN KEY (a, \"B\") REFERENCES s.t(x, y)",
            &["a", "B"],
            &["x", "y"],
            true,
        ),
        (
            Dialect::MySql,
            "FOREIGN KEY (`a`) REFERENCES `s`.`t` (`id`) MATCH FULL",
            &["a"],
            &["id"],
            false,
        ),
        (
            Dialect::SqlServer,
            "PRIMARY KEY CLUSTERED ([a]]b])",
            &["a]b"],
            &[],
            true,
        ),
        (
            Dialect::SqlServer,
            "UNIQUE CLUSTERED ([a])",
            &["a"],
            &[],
            false,
        ),
        (Dialect::Postgres, "(a) WHERE (a > 0)", &["a"], &[], false),
        (Dialect::Postgres, "(lower(a))", &[], &[], false),
    ];
    for (dialect, definition, columns, referenced, plain) in cases {
        let expected = Listed {
            columns: names(columns),
            referenced_columns: names(referenced),
            plain,
            ..Listed::default()
        };
        assert_eq!(listed(dialect, definition), expected, "{definition}");
    }
}

#[test]
fn reads_the_actions_of_a_foreign_key() {
    use ReferentialAction::*;
    let cases = [
        ("", None, None, true),
        (" ON DELETE CASCADE", Some(Cascade), None, true),
        (
            " ON UPDATE NO ACTION ON DELETE SET NULL",
            Some(SetNull),
            Some(NoAction),
            true,
        ),
        (
            " ON DELETE SET DEFAULT ON UPDATE RESTRICT",
            Some(SetDefault),
            Some(Restrict),
            true,
        ),
        // More than the actions is said, which has to be kept.
        (" ON DELETE SET NULL (a)", Some(SetNull), None, false),
        (" ON DELETE CASCADE DEFERRABLE", Some(Cascade), None, false),
        (" MATCH FULL ON DELETE CASCADE", None, None, false),
        (" ON DELETE SET", None, None, false),
    ];
    for (written, on_delete, on_update, plain) in cases {
        let definition = format!("FOREIGN KEY (a) REFERENCES s.t(x){written}");
        let read = listed(Dialect::Postgres, &definition);
        let found = (read.on_delete, read.on_update, read.plain);
        assert_eq!(found, (on_delete, on_update, plain), "{definition}");
    }
}

#[test]
fn finds_the_columns_an_index_uses() {
    let cases = [
        (Dialect::Postgres, "(lower(name))", "name", true),
        (Dialect::Postgres, "(lower(name))", "lower", false),
        (Dialect::Postgres, "(\"left\"(name, 1))", "left", false),
        (Dialect::Postgres, "(((a || 'name'::text)))", "name", false),
        (Dialect::Postgres, "(((a)::text))", "text", false),
        (Dialect::Postgres, "(a COLLATE \"C\")", "C", false),
        (Dialect::Postgres, "(lower(\"Name\"))", "Name", true),
        (Dialect::Postgres, "(lower(\"Name\"))", "name", false),
        (Dialect::Postgres, "(EXTRACT(year FROM d))", "year", false),
        (Dialect::Postgres, "(EXTRACT(year FROM d))", "d", true),
        (Dialect::Postgres, "(lower(key) DESC)", "key", true),
        (Dialect::Postgres, "(a) INCLUDE (b)", "b", true),
        (Dialect::Postgres, "(a) WHERE (b > 0)", "b", true),
        (Dialect::MySql, "((lower(`name`)))", "name", true),
        (Dialect::MySql, "((cast(`a` as char(9))))", "char", false),
        (Dialect::MySql, "(`a`(10), `b`)", "a", true),
        (Dialect::SqlServer, "([a]) WHERE ([b]>(0))", "b", true),
        (Dialect::Sqlite, "(Lower(NAME) desc)", "name", true),
        (Dialect::Sqlite, "(lower(a) desc)", "desc", false),
        (Dialect::Sqlite, "(lower(a), desc)", "desc", true),
        (Dialect::Sqlite, "(a) where key is not null", "key", true),
        (Dialect::Sqlite, "(cast(a as text))", "text", false),
    ];
    for (dialect, elements, column, expected) in cases {
        let found = mentions(dialect, elements, column);
        assert_eq!(found, expected, "{column} in {elements}");
    }
}

#[test]
fn a_word_of_a_type_or_phrase_is_no_column() {
    let postgres = [
        ("(((x)::timestamp with time zone))", "zone", false),
        ("(((x)::timestamp with time zone))", "time", false),
        ("(((x)::time(3) without time zone))", "without", false),
        ("((x AT TIME ZONE 'UTC'::text))", "zone", false),
        ("((x at time zone 'UTC'::text))", "zone", false),
        ("((x at time zone 'UTC'::text))", "time", false),
        ("((x at time zone 'UTC'::text))", "at", false),
        ("((x AT TIME ZONE zone))", "zone", true),
        ("((at AT TIME ZONE 'UTC'::text))", "at", true),
        ("(((x)::double precision))", "precision", false),
        ("(((x)::character varying))", "varying", false),
        ("(((x)::bit varying(3)))", "varying", false),
        ("(((x)::interval day to second))", "day", false),
        ("(((x)::interval day to second))", "to", false),
        ("(((x)::interval day to second))", "second", false),
        ("(((day)::interval day to second))", "day", true),
        ("(zone)", "zone", true),
        ("(lower(zone))", "zone", true),
        ("(a, zone DESC)", "zone", true),
        ("(a) WHERE (zone > 0)", "zone", true),
        ("(a) WHERE zone > 0", "zone", true),
        ("(\"zone\")", "zone", true),
        ("(varying, \"precision\", \"time\")", "varying", true),
        ("(varying, \"precision\", \"time\")", "precision", true),
        ("(varying, \"precision\", \"time\")", "time", true),
        (
            "((CASE WHEN (a > 0) THEN second ELSE day END))",
            "day",
            true,
        ),
    ]
    .map(|(elements, column, expected)| (Dialect::Postgres, elements, column, expected));
    let others = [
        (
            Dialect::MySql,
            "((cast(`x` as double precision)))",
            "precision",
            false,
        ),
        (
            Dialect::MySql,
            "((cast(`precision` as double precision)))",
            "precision",
            true,
        ),
        (
            Dialect::Sqlite,
            "(cast(x as double precision))",
            "precision",
            false,
        ),
        (
            Dialect::Sqlite,
            "(cast(x as char varying))",
            "varying",
            false,
        ),
        (
            Dialect::Sqlite,
            "(cast(varying as char varying))",
            "varying",
            true,
        ),
    ];
    // SQLite takes any words as the name of a type.
    let casts = [
        ("(cast(x as unsigned big int))", "unsigned", false),
        ("(cast(x as unsigned big int))", "big", false),
        ("(cast(x as unsigned big int))", "int", false),
        ("(cast(x as unsigned big int))", "x", true),
        ("(cast(x as varchar(10)))", "varchar", false),
        ("(cast(x as decimal(10, 2)))", "decimal", false),
        ("(cast(big as int))", "big", true),
        ("(lower(int) || cast(x as text))", "int", true),
        ("(cast(x as int), big)", "big", true),
    ]
    .map(|(elements, column, expected)| (Dialect::Sqlite, elements, column, expected));
    let cases = postgres.into_iter().chain(others).chain(casts);
    for (dialect, elements, column, expected) in cases {
        let found = mentions(dialect, elements, column);
        assert_eq!(found, expected, "{dialect}: {column} in {elements}");
    }
}

#[test]
fn reads_a_check_s_condition() {
    let cases = [
        (Dialect::Postgres, "CHECK ((n > 0))", Some("n > 0")),
        (
            Dialect::MySql,
            "CHECK ((`a` > 0) and (`b` > 0))",
            Some("(`a` > 0) and (`b` > 0)"),
        ),
        (Dialect::SqlServer, "CHECK ([n]>(0))", Some("[n]>(0)")),
        (Dialect::Postgres, "CHECK ((n > 0)) NOT VALID", None),
        (Dialect::Postgres, "EXCLUDE USING gist (a WITH =)", None),
    ];
    for (dialect, definition, condition) in cases {
        assert_eq!(check_condition(dialect, definition), condition);
    }
}
