//! The bookmarks, pinned above the data sources: a source, or an object of one, which can
//! be opened before its source is connected.

use df_core::workspace::{Bookmark, BookmarkedObject};
use gpui_kit::component::tree::TreeItem;
use gpui_kit::*;

use super::model::{SEP, SOURCE};
use super::roots::{Root, scoped_id};
use super::{ExplorerPanel, Node};
use crate::backend::SourceKey;

/// The id of the item that holds them.
pub(super) const BOOKMARKS: &str = "bookmarks";
const BOOKMARK: &str = "bookmark";

/// What a bookmark leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Source(SourceKey),
    Object(Node),
}

impl Target {
    pub fn source(&self) -> SourceKey {
        match self {
            Self::Source(key) => *key,
            Self::Object(node) => node.source,
        }
    }
}

impl ExplorerPanel {
    /// The item with the bookmarks; `None` without any.
    pub(super) fn bookmark_items(&mut self) -> Option<TreeItem> {
        let bookmarks = self.layout.bookmarks().iter();
        self.bookmarked = bookmarks.filter_map(|made| self.target_of(made)).collect();
        if self.bookmarked.is_empty() {
            return None;
        }
        let targets = self.bookmarked.iter().enumerate();
        let items = targets.map(|(ix, target)| {
            let name = match target {
                Target::Source(key) => self.root(*key).map(|root| root.backend.source_name()),
                Target::Object(node) => Some(node.name.clone()),
            };
            TreeItem::new(format!("{BOOKMARK}{SEP}{ix}"), name.unwrap_or_default())
        });
        let open = !self.closed.contains(BOOKMARKS);
        Some(
            TreeItem::new(BOOKMARKS, "Bookmarks")
                .children(items)
                .expanded(open),
        )
    }

    fn target_of(&self, bookmark: &Bookmark) -> Option<Target> {
        let of_source = |root: &&Root| root.backend.source_name() == bookmark.data_source;
        let source = self.roots.iter().find(of_source)?.backend.key();
        Some(match &bookmark.object {
            None => Target::Source(source),
            Some(object) => Target::Object(Node {
                source,
                kind: object.kind.clone(),
                schema: object.schema.clone(),
                name: object.name.clone(),
                routine: None,
            }),
        })
    }

    /// What the bookmark whose item is `id` leads to.
    pub(super) fn bookmarked(&self, id: &str) -> Option<&Target> {
        let ix = id.strip_prefix(BOOKMARK)?.strip_prefix(SEP)?;
        self.bookmarked.get(ix.parse::<usize>().ok()?)
    }

    fn bookmark_of(&self, target: &Target) -> Option<Bookmark> {
        Some(Bookmark {
            data_source: self.root(target.source())?.backend.source_name(),
            object: match target {
                Target::Source(_) => None,
                Target::Object(node) => Some(BookmarkedObject {
                    schema: node.schema.clone(),
                    kind: node.kind.clone(),
                    name: node.name.clone(),
                }),
            },
        })
    }

    pub(super) fn is_bookmarked(&self, target: &Target) -> bool {
        let bookmark = self.bookmark_of(target);
        bookmark.is_some_and(|bookmark| self.layout.bookmarks().contains(&bookmark))
    }

    /// Makes a bookmark of it, or removes the one there is.
    pub(super) fn toggle_bookmark(&mut self, target: &Target, cx: &mut Context<Self>) {
        if let Some(bookmark) = self.bookmark_of(target) {
            self.change_layout(cx, |layout| layout.toggle_bookmark(bookmark));
        }
    }

    pub(super) fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.tree.read(cx).selected_item() else {
            return;
        };
        let id = item.id.clone();
        let target = self.bookmarked(&id).cloned().or_else(|| {
            let (root, inner) = self.located(&id)?;
            match self.node(&id) {
                Some(node) => Some(Target::Object(node.clone())),
                None => (inner == SOURCE).then(|| Target::Source(root.backend.key())),
            }
        });
        if let Some(target) = target {
            self.toggle_bookmark(&target, cx);
        }
    }

    /// Opens an object's data, or else shows the target in its place.
    pub(super) fn follow_bookmark(
        &mut self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Object(node) if node.opens() => self.open_data(node, cx),
            Target::Object(node) => self.reveal_listed(node.clone(), window, cx),
            Target::Source(key) => {
                self.touch(*key, cx);
                self.open_folders_of(*key);
                self.rebuild_tree(Some(scoped_id(*key, SOURCE)), cx);
                self.focus_selected(window, cx);
            }
        }
    }
}
