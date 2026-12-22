use super::reformat;
use crate::lexer::{TokenKind, tokenize};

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

#[test]
fn writes_the_fixed_style() {
    for (source, expected) in CASES {
        assert_eq!(reformat(source), *expected, "source: {source:?}");
    }
}

#[test]
fn formatting_twice_changes_nothing_more() {
    for (source, _) in CASES {
        let once = reformat(source);
        assert_eq!(reformat(&once), once, "source: {source:?}");
    }
}

#[test]
fn only_whitespace_and_keyword_case_change() {
    let tokens = |sql: &str| -> Vec<(TokenKind, String)> {
        tokenize(sql)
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
    for (source, _) in CASES {
        assert_eq!(
            tokens(&reformat(source)),
            tokens(source),
            "source: {source:?}"
        );
    }
}
