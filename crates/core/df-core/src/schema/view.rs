//! Changing a view's comment and query in one script.

use df_driver_api::{Engine, ViewDefinition};
use df_sql::ddl;

use super::ScriptConfirmation;
use super::dialect::postgres_only;
use crate::CoreError;

/// What the user edited; `None` leaves that part alone. The caller keeps it while the
/// script runs, so a rejected query can be corrected and tried again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewChange {
    /// Empty removes the comment.
    pub comment: Option<String>,
    pub source: Option<String>,
}

impl ScriptConfirmation {
    /// Only the parts that differ from `view` are written.
    pub fn modify_view(
        engine: Engine,
        view: &ViewDefinition,
        change: &ViewChange,
    ) -> Result<Self, CoreError> {
        postgres_only(engine)?;
        if view.materialized {
            let name = format!("{}.{}", view.schema, view.name);
            return Err(CoreError::NotReplaceable(name));
        }
        let comment = change
            .comment
            .as_deref()
            .filter(|new| *new != view.comment.as_deref().unwrap_or_default())
            .map(|new| ddl::comment_on_view(&view.schema, &view.name, new));
        let source = change
            .source
            .as_deref()
            .filter(|new| ddl::without_terminator(new) != ddl::without_terminator(&view.source))
            .map(|new| ddl::replace_view(&view.schema, &view.name, &view.options, new));
        Ok(Self::new([comment, source].into_iter().flatten()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_only_what_changed() {
        let view = ViewDefinition {
            schema: "s".to_owned(),
            name: "v".to_owned(),
            materialized: false,
            source: " SELECT 1;".to_owned(),
            comment: Some("old".to_owned()),
            options: Vec::new(),
            reads: Vec::new(),
        };
        let change = |comment: Option<&str>, source: Option<&str>| ViewChange {
            comment: comment.map(str::to_owned),
            source: source.map(str::to_owned),
        };
        let cases = [
            (change(None, None), ""),
            (change(Some("old"), Some("SELECT 1")), ""),
            (change(Some(""), None), "comment on view s.v is null;"),
            (
                change(Some("new"), Some("select 2")),
                "comment on view s.v is 'new';\ncreate or replace view s.v as\nselect 2;",
            ),
        ];
        for (change, expected) in cases {
            let confirmation = ScriptConfirmation::modify_view(Engine::Postgres, &view, &change)
                .expect("supported");
            assert_eq!(confirmation.script(), expected);
        }
    }

    #[test]
    fn refuses_a_materialized_view() {
        let view = ViewDefinition {
            schema: "s".to_owned(),
            name: "m".to_owned(),
            materialized: true,
            source: "select 1".to_owned(),
            comment: None,
            options: Vec::new(),
            reads: Vec::new(),
        };
        let refused =
            ScriptConfirmation::modify_view(Engine::Postgres, &view, &ViewChange::default());
        assert!(matches!(refused, Err(CoreError::NotReplaceable(name)) if name == "s.m"));
    }
}
