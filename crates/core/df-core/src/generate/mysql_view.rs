//! A MySQL view as the one statement that creates it, in its own database, since its query
//! names tables with theirs. The definer and grants are not part of it.

use df_driver_api::ViewDefinition;
use df_sql::ddl::mysql::{ViewClauses, create_view};

use crate::CoreError;

/// Refuses a view with anything a MySQL statement would not carry over.
pub(super) fn statement(view: &ViewDefinition) -> Result<String, CoreError> {
    let refused = |what: &str| {
        let name = format!("{}.{}", view.schema, view.name);
        CoreError::UnexpectedResult(format!("{what} on the MySQL view {name}"))
    };
    if view.materialized {
        return Err(refused("`materialized`"));
    }
    if view.comment.is_some() {
        return Err(refused("a comment"));
    }
    let mut clauses = ViewClauses::default();
    for option in &view.options {
        let unknown = || refused(&format!("the option `{option}`"));
        let (name, value) = option.split_once('=').ok_or_else(unknown)?;
        let (clause, values): (_, &[&str]) = match name {
            "algorithm" => (&mut clauses.algorithm, &["UNDEFINED", "MERGE", "TEMPTABLE"]),
            "sql_security" => (&mut clauses.sql_security, &["DEFINER", "INVOKER"]),
            "check_option" => (&mut clauses.check_option, &["CASCADED", "LOCAL"]),
            // Any names: they are the server's own list.
            "column_list" => (&mut clauses.column_list, &[]),
            _ => return Err(unknown()),
        };
        if !values.is_empty() && !values.contains(&value) {
            return Err(unknown());
        }
        *clause = Some(value);
    }
    Ok(create_view(&view.schema, &view.name, clauses, &view.source))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(options: &[&str]) -> ViewDefinition {
        ViewDefinition {
            schema: "shop".to_owned(),
            name: "totals".to_owned(),
            materialized: false,
            source: "select `shop`.`t`.`a` AS `a` from `shop`.`t`".to_owned(),
            comment: None,
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            reads: vec![("shop".to_owned(), "t".to_owned())],
        }
    }

    #[test]
    fn creates_the_view_with_its_clauses() {
        let options = [
            "algorithm=TEMPTABLE",
            "sql_security=DEFINER",
            "check_option=CASCADED",
            "column_list=(`x=y`)",
        ];
        assert_eq!(
            statement(&view(&options)).unwrap(),
            "create algorithm = temptable sql security definer view `shop`.`totals` (`x=y`) as\n\
             select `shop`.`t`.`a` AS `a` from `shop`.`t`\nwith cascaded check option"
        );
    }

    #[test]
    fn refuses_what_it_cannot_write() {
        let commented = ViewDefinition {
            comment: Some("sums".to_owned()),
            ..view(&[])
        };
        let materialized = ViewDefinition {
            materialized: true,
            ..view(&[])
        };
        let views = [
            view(&["security_barrier=true"]),
            view(&["algorithm=OTHER"]),
            view(&["check_option"]),
            commented,
            materialized,
        ];
        for view in views {
            let refused = statement(&view);
            assert!(
                matches!(refused, Err(CoreError::UnexpectedResult(_))),
                "{view:?}: {refused:?}"
            );
        }
    }
}
