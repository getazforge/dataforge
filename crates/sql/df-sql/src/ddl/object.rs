//! Dropping and renaming, which every kind of object writes the same way. `kind` is the
//! keyword that names it, and the names are already quoted.

pub(super) fn drop_statement(kind: &str, name: &str, if_exists: bool, cascade: bool) -> String {
    let if_exists = if if_exists { "if exists " } else { "" };
    let cascade = if cascade { " cascade" } else { "" };
    format!("drop {kind} {if_exists}{name}{cascade}")
}

pub(super) fn rename_statement(kind: &str, name: &str, new_name: &str) -> String {
    format!("alter {kind} {name} rename to {new_name}")
}
