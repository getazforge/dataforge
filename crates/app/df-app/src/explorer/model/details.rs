//! What a table holds in the tree: its columns, keys and indexes, each in its folder.

use std::collections::HashMap;

use df_driver_api::{ColumnInfo, ForeignKey, TableDetails};
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use super::SEP;

/// A part of a table, which is not an object of its own: it has no menu and no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// What follows the name, such as a column's type; may be empty.
    pub note: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    Column { primary: bool },
    Key { primary: bool },
    ForeignKey,
    Index,
}

/// The folders of `table` that have something in them, or what there is to say in their
/// place while `details` has nothing to show.
pub(super) fn children(
    schema: &str,
    table: &str,
    details: Option<&Result<TableDetails, String>>,
    parts: &mut HashMap<SharedString, Part>,
) -> Vec<TreeItem> {
    let waiting = |text| vec![TreeItem::new(format!("p{SEP}{schema}{SEP}{table}"), text)];
    let details = match details {
        None => return waiting("loading…"),
        Some(Err(err)) => {
            let id = format!("e{SEP}{schema}{SEP}{table}");
            return vec![TreeItem::new(id, format!("error: {err}"))];
        }
        Some(Ok(details)) => details,
    };
    let folders: Vec<TreeItem> = folders(schema, details)
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(label, rows)| {
            let folder = format!("d{SEP}{schema}{SEP}{table}{SEP}{label}");
            let rows = rows.into_iter().map(|(name, part)| {
                let id = SharedString::from(format!("{folder}{SEP}{name}"));
                parts.insert(id.clone(), part);
                TreeItem::new(id, name.to_owned())
            });
            TreeItem::new(folder.clone(), label).children(rows.collect::<Vec<_>>())
        })
        .collect();
    if folders.is_empty() {
        waiting("(empty)")
    } else {
        folders
    }
}

type Rows<'a> = Vec<(&'a str, Part)>;

fn folders<'a>(schema: &str, details: &'a TableDetails) -> [(&'static str, Rows<'a>); 4] {
    let part = |kind, note: String| Part {
        kind,
        note: note.into(),
    };
    let primary = details.primary_key().map(|key| key.columns.as_slice());
    let columns = details.columns.iter().map(|column| {
        let primary = primary.is_some_and(|key| key.contains(&column.name));
        let kind = PartKind::Column { primary };
        (column.name.as_str(), part(kind, column_note(column)))
    });
    let keys = details.keys.iter().map(|key| {
        let kind = PartKind::Key {
            primary: key.primary,
        };
        (key.name.as_str(), part(kind, list(&key.columns)))
    });
    let foreign_keys = details.foreign_keys.iter().map(|key| {
        let note = foreign_key_note(schema, key);
        (key.name.as_str(), part(PartKind::ForeignKey, note))
    });
    let indexes = details.indexes.iter().map(|index| {
        let note = if index.unique { "unique" } else { "" };
        (index.name.as_str(), part(PartKind::Index, note.to_owned()))
    });
    [
        ("columns", columns.collect()),
        ("keys", keys.collect()),
        ("foreign keys", foreign_keys.collect()),
        ("indexes", indexes.collect()),
    ]
}

fn column_note(column: &ColumnInfo) -> String {
    if column.nullable {
        column.type_name.clone()
    } else {
        format!("{} not null", column.type_name)
    }
}

/// The columns, and what they refer to; its schema only when it is another one.
fn foreign_key_note(schema: &str, key: &ForeignKey) -> String {
    let columns = list(&key.columns);
    let table = &key.referenced_table;
    let referenced = list(&key.referenced_columns);
    if key.referenced_schema == schema {
        format!("{columns} → {table} {referenced}")
    } else {
        format!("{columns} → {}.{table} {referenced}", key.referenced_schema)
    }
}

fn list(columns: &[String]) -> String {
    format!("({})", columns.join(", "))
}
