//! Find usages of a database object: in its source's catalog, in the consoles open on that
//! source and in its query files.

mod popup;

use std::ops::Range;

use df_core::usages::{Usage, usages_in};
use df_core::workspace::QueryFile;
use df_core::{ObjectIndex, ObjectPath};
use gpui_kit::*;

use crate::explorer::Node;
use crate::palette::kind_name;
pub use popup::{UsagesDialog, open};

/// A text of the user's to look through.
pub struct Text {
    pub name: String,
    pub text: String,
    pub at: TextAt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextAt {
    Console(u64),
    File(QueryFile),
}

/// Where an object is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Object(Node),
    Text(TextAt, Range<usize>),
}

/// A row of the list.
struct Found {
    label: SharedString,
    /// Where it is.
    detail: SharedString,
    place: Place,
}

impl Found {
    fn object(usage: &Usage) -> Self {
        let by = &usage.by;
        let how = usage.foreign_key.as_deref();
        let how = how.unwrap_or_else(|| kind_name(&by.kind));
        Self {
            label: format!("{}.{}", by.schema, by.name).into(),
            detail: how.to_owned().into(),
            place: Place::Object(Node::from(by)),
        }
    }

    /// Whether `query`, in lower case, is in the row.
    fn has(&self, query: &str) -> bool {
        [&self.label, &self.detail]
            .iter()
            .any(|text| text.to_lowercase().contains(query))
    }
}

/// The lines of `texts` that name `target`.
fn in_texts(texts: Vec<Text>, target: &ObjectPath, index: &ObjectIndex) -> Vec<Found> {
    let texts = texts.into_iter();
    texts
        .flat_map(|Text { name, text, at }| {
            let used = usages_in(&text, target, index).into_iter();
            let found = used.map(|range| {
                let before = &text[..range.start];
                let line = before.matches('\n').count();
                let shown = text.lines().nth(line).unwrap_or_default().trim();
                Found {
                    label: shown.to_owned().into(),
                    detail: format!("{name}:{}", line + 1).into(),
                    place: Place::Text(at.clone(), range),
                }
            });
            found.collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests;
