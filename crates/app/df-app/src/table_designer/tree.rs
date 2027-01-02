//! The table as a tree: itself, a folder for each kind of its parts and what each holds,
//! with the tools that add, remove, copy and reorder them. Of a table of the server, what
//! is new, changed or removed looks it.

use df_core::{ColumnId, Part, Status};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Node, TableDesigner};
use crate::form_layout::{list_pane, list_row};
use crate::icons::icon_button;

/// The folders, in the order they are shown.
const FOLDERS: [(Part, &str); 5] = [
    (Part::Column, "columns"),
    (Part::Key, "keys"),
    (Part::ForeignKey, "foreign keys"),
    (Part::Index, "indexes"),
    (Part::Check, "checks"),
];

fn part_icon(part: Part) -> IconName {
    match part {
        Part::Column => IconName::Columns3,
        Part::Key => IconName::KeyRound,
        Part::ForeignKey => IconName::Link2,
        Part::Index => IconName::ListOrdered,
        Part::Check => IconName::Check,
    }
}

impl Node {
    /// The list "+" adds to with this node selected.
    pub(super) fn part(self) -> Part {
        match self {
            Self::Table => Part::Column,
            Self::Folder(part) | Self::Item(part, _) | Self::Removed(part, _) => part,
        }
    }
}

impl TableDesigner {
    /// The nodes from top to bottom.
    pub(super) fn nodes(&self) -> Vec<Node> {
        let folders = FOLDERS.iter().flat_map(|&(part, _)| {
            let items = (0..self.draft.len(part)).map(move |at| Node::Item(part, at));
            let removed = self.draft.removed(part).into_iter();
            let removed = removed.map(move |at| Node::Removed(part, at));
            std::iter::once(Node::Folder(part))
                .chain(items)
                .chain(removed)
        });
        std::iter::once(Node::Table).chain(folders).collect()
    }

    /// What a node is called, and what is said beside it.
    fn node_text(&self, node: Node) -> (String, String) {
        // A removed one is told as the server had it.
        let (draft, node) = match (node, self.draft.original()) {
            (Node::Removed(part, at), Some(original)) => (original, Node::Item(part, at)),
            _ => (&self.draft, node),
        };
        let columns = |ids: &[ColumnId]| draft.column_names(ids).join(", ");
        match node {
            Node::Table => (draft.name.clone(), draft.schema.clone()),
            Node::Folder(part) => {
                let name = FOLDERS.iter().find(|(of, _)| *of == part);
                let count = draft.len(part);
                let count = if count > 0 {
                    count.to_string()
                } else {
                    String::new()
                };
                (name.map_or("", |(_, name)| name).to_owned(), count)
            }
            Node::Item(Part::Column, at) => draft
                .columns
                .get(at)
                .map_or_else(Default::default, |c| (c.name.clone(), c.data_type.clone())),
            Node::Item(Part::Key, at) => draft.keys.get(at).map_or_else(Default::default, |key| {
                let kind = if key.primary { "primary key" } else { "unique" };
                (format!("({})", columns(&key.columns)), kind.to_owned())
            }),
            Node::Item(Part::ForeignKey, at) => {
                draft
                    .foreign_keys
                    .get(at)
                    .map_or_else(Default::default, |key| {
                        (
                            format!("({})", columns(&key.columns())),
                            key.ref_table.clone(),
                        )
                    })
            }
            Node::Item(Part::Index, at) => {
                draft
                    .indexes
                    .get(at)
                    .map_or_else(Default::default, |index| {
                        let unique = if index.unique { "unique" } else { "" };
                        (draft.index_name(index), unique.to_owned())
                    })
            }
            Node::Item(Part::Check, at) => {
                let check = draft.checks.get(at);
                let expression = check.map(|check| check.expression.clone());
                (expression.unwrap_or_default(), String::new())
            }
            // Only of a table of the server, which `original` answered for above.
            Node::Removed(..) => Default::default(),
        }
    }

    pub(super) fn add_node(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.draft.add(part);
        self.select(Node::Item(part, at), window, cx);
        self.focus(window, cx);
        self.changed(cx);
    }

    fn remove_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Node::Item(part, at) = self.selected else {
            return;
        };
        self.draft.remove(part, at);
        let left = self.draft.len(part);
        let next = match left.checked_sub(1) {
            Some(last) => Node::Item(part, at.min(last)),
            None => Node::Folder(part),
        };
        self.select(next, window, cx);
        self.changed(cx);
    }

    fn duplicate_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Node::Item(part, at) = self.selected else {
            return;
        };
        let copy = self.draft.duplicate(part, at);
        self.select(Node::Item(part, copy), window, cx);
        self.changed(cx);
    }

    /// A server's table takes new columns at its end, whatever order is shown, so
    /// nothing of it is moved.
    fn shift_node(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Node::Item(part, at) = self.selected else {
            return;
        };
        if self.draft.is_existing() {
            return;
        }
        if let Some(to) = self.draft.shift(part, at, down) {
            self.select(Node::Item(part, to), window, cx);
            self.changed(cx);
        }
    }

    fn restore_node(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Node::Removed(part, at) = self.selected else {
            return;
        };
        self.draft.restore(part, at);
        let last = self.draft.len(part).saturating_sub(1);
        self.select(Node::Item(part, at.min(last)), window, cx);
        self.changed(cx);
    }

    /// The arrows walk the tree, with Alt they move the node; Insert adds and Delete
    /// removes.
    fn tree_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let alt = event.keystroke.modifiers.alt;
        match event.keystroke.key.as_str() {
            "up" if alt => self.shift_node(false, window, cx),
            "down" if alt => self.shift_node(true, window, cx),
            key @ ("up" | "down") => {
                let nodes = self.nodes();
                let at = nodes.iter().position(|&node| node == self.selected);
                let next = at.and_then(|at| match key {
                    "up" => at.checked_sub(1),
                    _ => Some(at + 1),
                });
                if let Some(&node) = next.and_then(|next| nodes.get(next)) {
                    self.select(node, window, cx);
                }
            }
            "enter" => self.focus(window, cx),
            "insert" => self.add_node(self.selected.part(), window, cx),
            "delete" => self.remove_node(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let item = matches!(self.selected, Node::Item(..));
        let existing = self.draft.is_existing();
        let movable = item && !existing;
        let (at, last) = match self.selected {
            Node::Item(part, at) => (at, self.draft.len(part).saturating_sub(1)),
            _ => (0, 0),
        };
        let tool = |id: &'static str,
                    icon: IconName,
                    label: &'static str,
                    enabled: bool,
                    run: fn(&mut Self, &mut Window, &mut Context<Self>),
                    cx: &mut Context<Self>| {
            icon_button(id, icon, label)
                .small()
                .disabled(!enabled || self.running)
                .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
        };
        let restore = existing.then(|| {
            let removed = matches!(self.selected, Node::Removed(..));
            tool(
                "designer-restore",
                IconName::Undo2,
                "Restore",
                removed,
                Self::restore_node,
                cx,
            )
        });
        h_flex()
            .child(tool(
                "designer-add",
                IconName::Plus,
                "Add",
                true,
                |this, window, cx| this.add_node(this.selected.part(), window, cx),
                cx,
            ))
            .child(tool(
                "designer-remove",
                IconName::Minus,
                "Remove",
                item,
                Self::remove_node,
                cx,
            ))
            .child(tool(
                "designer-duplicate",
                IconName::CopyPlus,
                "Duplicate",
                item,
                Self::duplicate_node,
                cx,
            ))
            .child(tool(
                "designer-up",
                IconName::ArrowUp,
                "Move up",
                movable && at > 0,
                |this, window, cx| this.shift_node(false, window, cx),
                cx,
            ))
            .child(tool(
                "designer-down",
                IconName::ArrowDown,
                "Move down",
                movable && at < last,
                |this, window, cx| this.shift_node(true, window, cx),
                cx,
            ))
            .children(restore)
    }

    /// The colour of a node's name and what is said after it: what the script does to it,
    /// or that something in it is `wrong`.
    pub(super) fn node_state(
        &self,
        node: Node,
        wrong: bool,
        cx: &App,
    ) -> (Option<Hsla>, &'static str) {
        let theme = cx.theme();
        if wrong {
            return (Some(theme.danger), " (wrong)");
        }
        match node {
            Node::Item(part, at) => match self.draft.status(part, at) {
                Status::New => (Some(theme.success), " (new)"),
                Status::Changed => (Some(theme.warning), " (changed)"),
                Status::Unchanged => (None, ""),
            },
            Node::Removed(..) => (Some(theme.muted_foreground), " (removed)"),
            Node::Table | Node::Folder(_) => (None, ""),
        }
    }

    fn node_row(&self, row: usize, node: Node, wrong: bool, cx: &mut Context<Self>) -> Div {
        let (name, detail) = self.node_text(node);
        let (color, state) = self.node_state(node, wrong, cx);
        let muted = cx.theme().muted_foreground;
        let (depth, icon) = match node {
            Node::Table => (0., IconName::Table2),
            Node::Folder(_) => (1., IconName::Folder),
            Node::Item(part, _) | Node::Removed(part, _) => (2., part_icon(part)),
        };
        let label = format!("{name} {detail}").trim().to_owned() + state;
        let content = h_flex()
            .id(("designer-node", row))
            .test_support()
            .role(Role::Label)
            .aria_label(label)
            .gap_1p5()
            .pl(px(16.) * depth)
            .when_some(color, |content, color| content.text_color(color))
            .when(matches!(node, Node::Removed(..)), |content| {
                content.line_through()
            })
            .child(Icon::new(icon).small())
            .child(name)
            .child(div().text_color(muted).child(detail));
        let item = list_row(("designer-row", row), node == self.selected, cx)
            .child(content)
            .on_click(cx.listener(move |this, _, window, cx| this.select(node, window, cx)));
        div().child(item)
    }

    pub(super) fn tree(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let problems = self.draft.problems();
        let wrong = |node: Node| {
            problems.iter().any(|problem| match node {
                Node::Table => problem.part.is_none(),
                Node::Item(part, at) => problem.part == Some(part) && problem.position == at,
                Node::Folder(_) | Node::Removed(..) => false,
            })
        };
        let rows: Vec<_> = self
            .nodes()
            .into_iter()
            .enumerate()
            .map(|(row, node)| self.node_row(row, node, wrong(node), cx))
            .collect();
        let tools = self.tools(cx);
        div()
            .h_full()
            .track_focus(&self.tree_focus)
            .on_key_down(cx.listener(Self::tree_key))
            .child(list_pane("designer-tree", tools, rows, cx))
    }
}
