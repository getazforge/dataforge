//! Primary, unique and foreign keys, as `create table` and `alter table` declare them.

use super::create::names;
use crate::quote::Quote;

/// A primary key or a unique constraint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableKey {
    /// Empty to let the server name it by its own convention.
    pub name: String,
    /// In key order.
    pub columns: Vec<String>,
}

impl TableKey {
    pub fn unnamed(columns: Vec<String>) -> Self {
        Self {
            name: String::new(),
            columns,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForeignKey {
    /// Empty to let the server name it by its own convention.
    pub name: String,
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    /// `None` leaves it to the server, whose default is not the same on every engine.
    pub on_delete: Option<ReferentialAction>,
    pub on_update: Option<ReferentialAction>,
}

/// What a foreign key does with its rows when the one they point at is deleted or gets
/// another key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferentialAction {
    NoAction,
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
}

impl ReferentialAction {
    pub(super) const ALL: [Self; 5] = [
        Self::NoAction,
        Self::Restrict,
        Self::Cascade,
        Self::SetNull,
        Self::SetDefault,
    ];

    /// As SQL writes it.
    pub fn sql(self) -> &'static str {
        match self {
            Self::NoAction => "no action",
            Self::Restrict => "restrict",
            Self::Cascade => "cascade",
            Self::SetNull => "set null",
            Self::SetDefault => "set default",
        }
    }
}

/// What goes before a constraint to name it.
pub(super) fn constraint_name(name: &str, quote: Quote) -> String {
    if name.is_empty() {
        String::new()
    } else {
        format!("constraint {} ", quote(name))
    }
}

pub(super) fn primary_key_element(key: &TableKey, quote: Quote) -> String {
    let name = constraint_name(&key.name, quote);
    format!("{name}primary key ({})", names(&key.columns, quote))
}

pub(super) fn unique_element(key: &TableKey, quote: Quote) -> String {
    let name = constraint_name(&key.name, quote);
    format!("{name}unique ({})", names(&key.columns, quote))
}

/// `referenced` is the other table as the engine writes it here.
pub(super) fn foreign_key_element(key: &ForeignKey, referenced: &str, quote: Quote) -> String {
    let mut element = format!(
        "{}foreign key ({}) references {referenced} ({})",
        constraint_name(&key.name, quote),
        names(&key.columns, quote),
        names(&key.ref_columns, quote)
    );
    for (event, action) in [("delete", key.on_delete), ("update", key.on_update)] {
        if let Some(action) = action {
            element += &format!(" on {event} {}", action.sql());
        }
    }
    element
}
