//! A SQLite view as the one statement that creates it.

use df_driver_api::{Engine, ViewDefinition};
use df_sql::ddl::sqlite::create_view;

use super::view::{refuse_extras, refused};
use crate::CoreError;

/// Refuses a view with anything a SQLite statement would not carry over.
pub(super) fn statement(view: &ViewDefinition) -> Result<String, CoreError> {
    refuse_extras(Engine::Sqlite, view)?;
    let mut column_list = None;
    for option in &view.options {
        let Some(("column_list", columns)) = option.split_once('=') else {
            let what = format!("the option `{option}`");
            return Err(refused(Engine::Sqlite, view, &what));
        };
        column_list = Some(columns);
    }
    Ok(create_view(
        &view.schema,
        &view.name,
        column_list,
        &view.source,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_session::Scripted;
    use crate::view_ddl;

    fn view(options: &[&str]) -> ViewDefinition {
        ViewDefinition {
            schema: "main".to_owned(),
            name: "totals".to_owned(),
            materialized: false,
            source: "select a from t".to_owned(),
            comment: None,
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            reads: vec![("main".to_owned(), "t".to_owned())],
        }
    }

    #[tokio::test]
    async fn scripts_the_view_with_its_columns() {
        let cases = [
            (
                view(&[]),
                "create view \"main\".\"totals\" as\nselect a from t;\n",
            ),
            (
                view(&["column_list=([x=y])"]),
                "create view \"main\".\"totals\" ([x=y]) as\nselect a from t;\n",
            ),
        ];
        for (view, expected) in cases {
            let mut session = Scripted {
                views: vec![view],
                ..Scripted::default()
            };
            let script = view_ddl(Engine::Sqlite, &mut session, "main", "totals").await;
            assert_eq!(script.unwrap(), expected);
        }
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
        for view in [view(&["check_option=ON"]), commented, materialized] {
            let refused = statement(&view);
            assert!(
                matches!(refused, Err(CoreError::UnexpectedResult(_))),
                "{view:?}: {refused:?}"
            );
        }
    }
}
