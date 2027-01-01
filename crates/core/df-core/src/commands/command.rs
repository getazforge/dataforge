use super::destructive::Destructive;
use crate::goto::ObjectKind;
use crate::keymap::{Action, Chord, Keymap, Shortcut};

/// The part of a menu a command sits in. A separator goes between two groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Open,
    Copy,
    /// What tells more of an object, or leads back to it.
    Navigate,
    GenerateSql,
    Transfer,
    Change,
    Drop,
    /// Commands of the application, which no object's menu shows.
    App,
    /// The windows docked around the editor area, which no object's menu shows either.
    ToolWindows,
}

impl Group {
    /// The title of the submenu that holds the group, if it has one.
    pub fn submenu(self) -> Option<&'static str> {
        match self {
            Self::GenerateSql => Some("Generate SQL"),
            Self::ToolWindows => Some("Tool windows"),
            _ => None,
        }
    }

    /// Whether its commands are the application's, and not an object's.
    pub fn is_of_app(self) -> bool {
        matches!(self, Self::App | Self::ToolWindows)
    }
}

/// A set of object kinds, held as bits so that the registry is a constant.
#[derive(Clone, Copy, Debug)]
pub(super) struct Kinds(u8);

impl Kinds {
    pub(super) const NONE: Self = Self(0);
    pub(super) const SCHEMA: Self = Self(1);
    pub(super) const TABLE: Self = Self(1 << 1);
    pub(super) const PARTITION: Self = Self(1 << 2);
    pub(super) const VIEW: Self = Self(1 << 3);
    pub(super) const MATERIALIZED_VIEW: Self = Self(1 << 4);
    pub(super) const ROUTINE: Self = Self(1 << 5);

    pub(super) const fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn contains(self, kind: &ObjectKind) -> bool {
        let one = match kind {
            ObjectKind::Schema => Self::SCHEMA,
            ObjectKind::Table => Self::TABLE,
            ObjectKind::Partition { .. } => Self::PARTITION,
            ObjectKind::View => Self::VIEW,
            ObjectKind::MaterializedView => Self::MATERIALIZED_VIEW,
            ObjectKind::Routine => Self::ROUTINE,
        };
        self.0 & one.0 != 0
    }
}

/// Where a command's id comes from: a command with a shortcut takes its action's.
#[derive(Clone, Copy, Debug)]
pub(super) enum Id {
    Action(Action),
    Own(&'static str),
    /// With keys that no keymap changes.
    Fixed(&'static str, Chord),
}

#[derive(Debug)]
pub struct Command {
    pub(super) id: Id,
    pub(super) title: &'static str,
    pub(super) group: Group,
    pub(super) kinds: Kinds,
    pub(super) destructive: Option<Destructive>,
}

impl Command {
    pub(super) const fn new(id: Id, title: &'static str, group: Group, kinds: Kinds) -> Self {
        Self {
            id,
            title,
            group,
            kinds,
            destructive: None,
        }
    }

    /// The stable name of the command.
    pub fn id(&self) -> &'static str {
        match self.id {
            Id::Action(action) => action.id(),
            Id::Own(id) | Id::Fixed(id, _) => id,
        }
    }

    pub fn title(&self) -> &'static str {
        self.title
    }

    pub fn group(&self) -> Group {
        self.group
    }

    /// Whether the menu of an object of this kind shows the command.
    pub fn applies_to(&self, kind: &ObjectKind) -> bool {
        self.kinds.contains(kind)
    }

    /// A destructive command is confirmed with the SQL it will run before anything is
    /// sent: see [`Command::object_action`].
    pub fn is_destructive(&self) -> bool {
        self.destructive.is_some()
    }

    pub fn shortcut(&self, keymap: &Keymap) -> Option<Shortcut> {
        match self.id {
            Id::Action(action) => keymap.shortcut(action),
            Id::Own(_) => None,
            Id::Fixed(_, keys) => Some(keys.into()),
        }
    }
}
