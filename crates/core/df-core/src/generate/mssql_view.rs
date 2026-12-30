//! A SQL Server view as the one statement that creates it. Permissions are not part of it.

use df_driver_api::{Engine, ViewDefinition};
use df_sql::ddl::mssql::{ViewClauses, create_view};

use super::view::{refuse_extras, refused};
use crate::CoreError;

/// Refuses a view with anything a SQL Server statement would not carry over.
pub(super) fn statement(view: &ViewDefinition) -> Result<String, CoreError> {
    refuse_extras(Engine::SqlServer, view)?;
    let mut clauses = ViewClauses::default();
    for option in &view.options {
        match option.split_once('=') {
            Some(("column_list", columns)) => clauses.column_list = Some(columns),
            Some(("schemabinding", "ON")) => clauses.schemabinding = true,
            Some(("view_metadata", "ON")) => clauses.view_metadata = true,
            Some(("check_option", "ON")) => clauses.check_option = true,
            _ => {
                let what = format!("the option `{option}`");
                return Err(refused(Engine::SqlServer, view, &what));
            }
        }
    }
    Ok(create_view(&view.schema, &view.name, clauses, &view.source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_session::Scripted;
    use crate::view_ddl;

    fn view(options: &[&str]) -> ViewDefinition {
        ViewDefinition {
            schema: "dbo".to_owned(),
            name: "totals".to_owned(),
            materialized: false,
            source: "select a from dbo.t".to_owned(),
            comment: None,
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            reads: vec![("dbo".to_owned(), "t".to_owned())],
        }
    }

    #[tokio::test]
    async fn scripts_the_view_with_its_clauses() {
        let every = [
            "check_option=ON",
            "column_list=([x=y])",
            "schemabinding=ON",
            "view_metadata=ON",
        ];
        let cases = [
            (
                view(&[]),
                "create view [dbo].[totals] as\nselect a from dbo.t;\n",
            ),
            (
                view(&every),
                "create view [dbo].[totals] ([x=y]) with schemabinding, view_metadata as\n\
                 select a from dbo.t\nwith check option;\n",
            ),
        ];
        for (view, expected) in cases {
            let mut session = Scripted {
                views: vec![view],
                ..Scripted::default()
            };
            let script = view_ddl(Engine::SqlServer, &mut session, "dbo", "totals").await;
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
        let views = [
            view(&["encryption=ON"]),
            view(&["schemabinding=OFF"]),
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
