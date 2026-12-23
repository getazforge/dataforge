//! Dropping, renaming and commenting, which every kind of object writes the same way. `kind` is the
//! keyword that names it, and the names are already quoted.

use crate::quote::literal;

pub(super) fn drop_statement(kind: &str, name: &str, if_exists: bool, cascade: bool) -> String {
    let if_exists = if if_exists { "if exists " } else { "" };
    let cascade = if cascade { " cascade" } else { "" };
    format!("drop {kind} {if_exists}{name}{cascade}")
}

pub(super) fn rename_statement(kind: &str, name: &str, new_name: &str) -> String {
    format!("alter {kind} {name} rename to {new_name}")
}

/// An empty comment removes it.
pub(super) fn comment_statement(kind: &str, name: &str, comment: &str) -> String {
    let comment = if comment.is_empty() {
        "null".to_owned()
    } else {
        literal(comment)
    };
    format!("comment on {kind} {name} is {comment}")
}
