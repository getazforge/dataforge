use super::{ColumnBreaks, KeywordCase, Style, reformat};
use crate::Dialect;
use crate::lexer::{TokenKind, tokenize_as};

/// Source and its formatted form.
const CASES: &[(&str, &str)] = &[
    (
        "SELECT id,name FROM catalog.categories WHERE parent_id IS NULL ORDER BY id",
        "select id, name\nfrom catalog.categories\nwhere parent_id is null\norder by id",
    ),
    (
        "select c.Title, count( * ) From a AS c LEFT OUTER JOIN b ON b.id=c.id inner join d using(id) \
         group   by c.Title having count(*)>=2 limit 10",
        "select c.Title, count(*)\nfrom a as c\nleft outer join b on b.id = c.id\n\
         inner join d using(id)\ngroup by c.Title\nhaving count(*) >= 2\nlimit 10",
    ),
    (
        "SELECT * FROM (SELECT id FROM t WHERE x IN (SELECT y FROM u)) s",
        "select *\nfrom (select id\nfrom t\nwhere x in (select y\nfrom u)) s",
    ),
    (
        "SELECT CASE WHEN a<>1 THEN -1 ELSE a - 1 END,extract(EPOCH FROM ts),left(n,2) FROM t",
        "select case when a <> 1 then -1 else a - 1 end, extract(EPOCH from ts), left(n, 2)\nfrom t",
    ),
    (
        "-- Totals\nSELECT /* FROM here */ 1 -- one\n , 2\nFROM t",
        "-- Totals\nselect /* FROM here */ 1 -- one\n, 2\nfrom t",
    ),
    (
        "SELECT 'SELECT  From Where',E'a\\'B',$f$ ORDER  BY $f$ AS \"Order  By\" FROM \"Mixed\"",
        "select 'SELECT  From Where', E'a\\'B', $f$ ORDER  BY $f$ as \"Order  By\"\nfrom \"Mixed\"",
    ),
    (
        "DELETE FROM t WHERE a IS DISTINCT FROM b;GRANT SELECT ON t TO r ;\n\nSELECT 1;",
        "delete from t\nwhere a is distinct from b;\ngrant select on t to r;\nselect 1;",
    ),
    (
        "select a::int,b[1],:id,x=:y,a=-1,b<=+2,c||'z',j->>'k',1e-5,.5,t.*",
        "select a::int, b[1], :id, x = :y, a = -1, b <= +2, c || 'z', j ->> 'k', 1e-5, .5, t.*",
    ),
    (
        "select B'1',X'ff',U&'d\\0061',current_date-1,a@-1",
        "select B'1', X'ff', U&'d\\0061', current_date - 1, a @- 1",
    ),
    ("select 'a'\n  'b'", "select 'a'\n'b'"),
    ("", ""),
    ("  \n\t ", ""),
    ("SELECT (a, FROM", "select (a, from"),
    ("select ) ) Where 'open  ", "select))\nwhere 'open  "),
    ("select 1 /* open  ", "select 1 /* open  "),
    ("SELECT $ta", "select $ta"),
];

/// The same in the other dialects, where PostgreSQL's reading would change the statement.
const DIALECT_CASES: &[(Dialect, &str, &str)] = &[
    (
        Dialect::MySql,
        "SELECT `Order  Id`,@a,@@version # FROM here\n FROM `t` WHERE a='x\\' or 1' AND b=@a",
        "select `Order  Id`, @a, @@version # FROM here\nfrom `t`\nwhere a = 'x\\' or 1' and b = @a",
    ),
    (
        Dialect::MySql,
        "set @a:=5--1;grant all on Shop.* to 'ann'@'localhost'",
        "set @a:= 5 - -1;\ngrant all on Shop.* to 'ann'@'localhost'",
    ),
    // The case of a name counts on some servers, and `Type` may be one.
    (
        Dialect::MySql,
        "SELECT Id FROM Type",
        "select Id\nfrom Type",
    ),
    (
        Dialect::SqlServer,
        "SELECT TOP 5 [Order  Id],N'x' FROM #tmp WHERE [a].[b]=@id",
        "select top 5 [Order  Id], N'x'\nfrom #tmp\nwhere [a].[b] = @id",
    ),
    (
        Dialect::Sqlite,
        "SELECT ?1,@a,:b,$c FROM [t] WHERE `x` ISNULL",
        "select ?1, @a, :b, $c\nfrom [t]\nwhere `x` isnull",
    ),
];

const STYLED: &str = "SELECT a,b,f(c,d), -- last\n (SELECT x,y FROM u) FROM t JOIN v ON v.a=t.a \
     AND v.b=t.b WHERE a BETWEEN 1 AND 2 AND (b=1 OR c=2) \
     OR CASE WHEN a=1 AND b=2 THEN 1 END=1 ORDER BY a,b";

/// Every source with its dialect.
fn sources() -> impl Iterator<Item = (Dialect, &'static str)> {
    let postgres = CASES.iter().map(|(source, _)| *source);
    postgres
        .chain([STYLED])
        .map(|source| (Dialect::Postgres, source))
        .chain(
            DIALECT_CASES
                .iter()
                .map(|(dialect, source, _)| (*dialect, *source)),
        )
}

/// Every combination of the options.
fn styles() -> Vec<Style> {
    let mut styles = Vec::new();
    for keyword_case in [
        KeywordCase::Lower,
        KeywordCase::Upper,
        KeywordCase::AsWritten,
    ] {
        for column_breaks in [
            ColumnBreaks::Never,
            ColumnBreaks::AfterComma,
            ColumnBreaks::BeforeComma,
        ] {
            for (break_conditions, indent_subqueries) in
                [(false, false), (false, true), (true, false), (true, true)]
            {
                styles.push(Style {
                    keyword_case,
                    column_breaks,
                    break_conditions,
                    indent_subqueries,
                    indent: 2,
                    indent_with_tabs: false,
                });
            }
        }
    }
    styles
}

#[test]
fn writes_the_default_style() {
    let postgres = CASES
        .iter()
        .map(|(from, to)| (Dialect::Postgres, *from, *to));
    for (dialect, source, expected) in postgres.chain(DIALECT_CASES.iter().copied()) {
        let formatted = reformat(dialect, source, &Style::default());
        assert_eq!(formatted, expected, "{dialect}: {source:?}");
    }
}

#[test]
fn writes_what_the_style_asks_for() {
    let all = Style {
        keyword_case: KeywordCase::Upper,
        column_breaks: ColumnBreaks::AfterComma,
        break_conditions: true,
        indent_subqueries: true,
        indent: 2,
        indent_with_tabs: false,
    };
    assert_eq!(
        reformat(Dialect::Postgres, STYLED, &all),
        "SELECT a,\n  b,\n  f(c, d), -- last\n  (SELECT x,\n    y\n  FROM u)\nFROM t\n\
         JOIN v ON v.a = t.a\n  AND v.b = t.b\nWHERE a BETWEEN 1 AND 2\n  AND (b = 1 OR c = 2)\n\
         \x20 OR CASE WHEN a = 1 AND b = 2 THEN 1 END = 1\nORDER BY a, b"
    );
    let commas_first = Style {
        column_breaks: ColumnBreaks::BeforeComma,
        ..Style::default()
    };
    assert_eq!(
        reformat(Dialect::Postgres, "select a, b from t", &commas_first),
        "select a\n    , b\nfrom t"
    );
}

#[test]
fn a_level_is_one_tab_when_the_style_indents_with_tabs() {
    let style = Style {
        indent_subqueries: true,
        indent_with_tabs: true,
        ..Style::default()
    };
    assert_eq!(
        reformat(Dialect::Postgres, "select (select 1 from u) from t", &style),
        "select (select 1\n\tfrom u)\nfrom t"
    );
}

#[test]
fn names_that_are_also_keywords_are_never_upper_cased() {
    let upper = Style {
        keyword_case: KeywordCase::Upper,
        ..Style::default()
    };
    assert_eq!(
        reformat(Dialect::Postgres, "select Name, type from t", &upper),
        "SELECT Name, type\nFROM t"
    );
}

#[test]
fn formatting_twice_changes_nothing_more_in_any_style() {
    for style in styles() {
        for (dialect, source) in sources() {
            let once = reformat(dialect, source, &style);
            let twice = reformat(dialect, &once, &style);
            assert_eq!(twice, once, "{style:?} {dialect}: {source:?}");
        }
    }
}

#[test]
fn only_whitespace_and_keyword_case_change_in_any_style() {
    let tokens = |dialect, sql: &str| -> Vec<(TokenKind, String)> {
        tokenize_as(dialect, sql)
            .into_iter()
            .filter(|t| t.kind != TokenKind::Whitespace)
            .map(|t| {
                let text = t.text(sql);
                match t.kind {
                    TokenKind::Word => (t.kind, text.to_lowercase()),
                    _ => (t.kind, text.to_owned()),
                }
            })
            .collect()
    };
    for style in styles() {
        for (dialect, source) in sources() {
            assert_eq!(
                tokens(dialect, &reformat(dialect, source, &style)),
                tokens(dialect, source),
                "{style:?} {dialect}: {source:?}"
            );
        }
    }
}
