use super::*;

/// `text` with each styled piece as `name[piece]`.
fn styled(dialect: Dialect, text: &str) -> String {
    let mut highlighter = SqlHighlighter::new(dialect);
    highlighter.read(text, true);
    let mut out = String::new();
    let mut done = 0;
    for (span, name) in &highlighter.styled {
        out += &text[done..span.start];
        out += &format!("{name}[{}]", &text[span.clone()]);
        done = span.end;
    }
    out + &text[done..]
}

#[test]
fn styles_what_the_words_are() {
    assert_eq!(
        styled(
            Dialect::Postgres,
            "SELECT count(id), 'a' FROM shop.orders o -- all\nWHERE o.table > 1.5"
        ),
        "keyword[SELECT] function[count](id), string['a'] keyword[FROM] \
         type[shop].type[orders] o comment[-- all\n]keyword[WHERE] o.table > number[1.5]"
    );
    assert_eq!(
        styled(Dialect::Postgres, "insert into t(a) values (1)"),
        "keyword[insert] keyword[into] type[t](a) keyword[values] (number[1])"
    );
}

#[test]
fn a_comment_is_one_only_where_the_dialect_says_so() {
    let hash = "select 1 # one";
    assert!(styled(Dialect::MySql, hash).ends_with("comment[# one]"));
    assert!(!styled(Dialect::Postgres, hash).contains("comment"));
    let bracket = "select 1 from [order's]";
    assert!(styled(Dialect::SqlServer, bracket).ends_with("type[[order's]]"));
    assert!(styled(Dialect::Postgres, bracket).contains("string['s]]"));
}

#[test]
fn the_runs_cover_exactly_the_range_asked_for() {
    struct NoStyles;
    impl HighlightStyleResolver for NoStyles {
        fn style(&self, _: &str) -> Option<HighlightStyle> {
            None
        }
    }
    let text = "select 'año', b from t where x = 1; -- end";
    let mut highlighter = SqlHighlighter::new(Dialect::Postgres);
    highlighter.read(text, false);
    for start in 0..text.len() {
        for end in start + 1..=text.len() {
            let runs = highlighter.styles(&(start..end), &NoStyles);
            let mut at = start;
            for (run, _) in runs {
                assert_eq!(run.start, at);
                assert!(run.end > run.start);
                at = run.end;
            }
            assert_eq!(at, end);
        }
    }
}

#[test]
fn statements_and_parentheses_fold() {
    let folds = |text: &str| -> Vec<_> {
        let mut highlighter = SqlHighlighter::new(Dialect::Postgres);
        highlighter.read(text, true);
        let folds = highlighter.fold_ranges(&Rope::from(text));
        folds
            .iter()
            .map(|fold| (fold.start_line, fold.end_line))
            .collect()
    };
    // Each statement hides all but its first line, the subquery what is inside.
    assert_eq!(
        folds("select a\nfrom (\n  select 1\n) t;\nselect 2;\nselect b\nfrom t"),
        [(0, 4), (1, 3), (5, 7)]
    );
    assert_eq!(folds("select 1; select 2"), []);
    // The next statement stays in sight.
    assert_eq!(folds("select a,\nb\nfrom t; select 2"), [(0, 2)]);
}
