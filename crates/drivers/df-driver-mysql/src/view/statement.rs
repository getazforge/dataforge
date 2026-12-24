//! The parts of the statement `show create view` answers with:
//! `CREATE ALGORITHM=… DEFINER=… SQL SECURITY … VIEW name [(columns)] AS query
//! [WITH … CHECK OPTION]`.

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Created {
    /// The clauses, as `name=value`.
    pub(super) options: Vec<String>,
    pub(super) source: String,
}

/// `None` for a statement with anything this does not expect.
pub(super) fn parse(statement: &str) -> Option<Created> {
    let rest = statement.strip_prefix("CREATE ALGORITHM=")?;
    let (algorithm, rest) = rest.split_once(" DEFINER=")?;
    // The definer is `user@host`, or a name alone.
    let rest = after_name(rest)?;
    let rest = match rest.strip_prefix('@') {
        Some(host) => after_name(host)?,
        None => rest,
    };
    let rest = rest.strip_prefix(" SQL SECURITY ")?;
    let (security, rest) = rest.split_once(" VIEW ")?;
    let rest = after_name(rest)?;
    let rest = match rest.strip_prefix('.') {
        Some(name) => after_name(name)?,
        None => rest,
    };
    let mut options = vec![
        format!("algorithm={algorithm}"),
        format!("sql_security={security}"),
    ];
    let (columns, rest) = column_list(rest)?;
    let mut source = rest.strip_prefix(" AS ")?;
    // A query cannot end in these words outside a string, which would end in a quote.
    for check in ["CASCADED", "LOCAL"] {
        let clause = format!(" WITH {check} CHECK OPTION");
        if let Some(query) = source.strip_suffix(&clause) {
            options.push(format!("check_option={check}"));
            source = query;
        }
    }
    options.extend(columns.map(|columns| format!("column_list={columns}")));
    Some(Created {
        options,
        source: source.to_owned(),
    })
}

/// The column list `text` starts with, if any, and what follows it.
fn column_list(text: &str) -> Option<(Option<&str>, &str)> {
    let Some(mut rest) = text.strip_prefix(" (") else {
        return Some((None, text));
    };
    loop {
        rest = after_name(rest)?;
        match rest.strip_prefix(',') {
            Some(next) => rest = next,
            None => break,
        }
    }
    let rest = rest.strip_prefix(')')?;
    let list = &text[1..text.len() - rest.len()];
    Some((Some(list), rest))
}

/// What follows the quoted name `text` starts with. The quote is a backtick, or a double
/// quote under `ANSI_QUOTES`, and is doubled inside the name.
fn after_name(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '`' | '"'))?;
    let mut rest = &text[1..];
    loop {
        rest = &rest[rest.find(quote)? + 1..];
        match rest.strip_prefix(quote) {
            Some(next) => rest = next,
            None => return Some(rest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn created(options: &[&str], source: &str) -> Option<Created> {
        Some(Created {
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            source: source.to_owned(),
        })
    }

    #[test]
    fn reads_the_clauses_and_the_query() {
        let statement = "CREATE ALGORITHM=MERGE DEFINER=`audit`@`%` SQL SECURITY INVOKER \
                         VIEW `shop`.`v` AS select `shop`.`t`.`a` AS `a` from `shop`.`t` \
                         WITH LOCAL CHECK OPTION";
        let options = [
            "algorithm=MERGE",
            "sql_security=INVOKER",
            "check_option=LOCAL",
        ];
        let source = "select `shop`.`t`.`a` AS `a` from `shop`.`t`";
        assert_eq!(parse(statement), created(&options, source));
    }

    #[test]
    fn a_name_cannot_end_the_header() {
        let statement = "CREATE ALGORITHM=UNDEFINED DEFINER=`a``@ VIEW `@`%` SQL SECURITY \
                         DEFINER VIEW `s`.`v AS ``x` (`k) AS `,`m,n`) AS select 1 AS `a`,\
                         ' WITH LOCAL CHECK OPTION' AS `b`";
        let options = [
            "algorithm=UNDEFINED",
            "sql_security=DEFINER",
            "column_list=(`k) AS `,`m,n`)",
        ];
        let source = "select 1 AS `a`,' WITH LOCAL CHECK OPTION' AS `b`";
        assert_eq!(parse(statement), created(&options, source));
    }

    #[test]
    fn reads_double_quoted_names() {
        let statement = "CREATE ALGORITHM=TEMPTABLE DEFINER=\"u\"@\"h\" SQL SECURITY DEFINER \
                         VIEW \"v\" AS select 1 AS \"a\" WITH CASCADED CHECK OPTION";
        let options = [
            "algorithm=TEMPTABLE",
            "sql_security=DEFINER",
            "check_option=CASCADED",
        ];
        assert_eq!(parse(statement), created(&options, "select 1 AS \"a\""));
    }

    #[test]
    fn refuses_what_it_does_not_expect() {
        let statements = [
            "",
            "CREATE VIEW `v` AS select 1",
            "CREATE ALGORITHM=MERGE DEFINER=`u`@`h` SQL SECURITY DEFINER VIEW `v` \
             COMMENT 'x' AS select 1",
            "CREATE ALGORITHM=MERGE DEFINER=`u`@`h` SQL SECURITY DEFINER VIEW `v",
        ];
        for statement in statements {
            assert_eq!(parse(statement), None, "{statement}");
        }
    }
}
