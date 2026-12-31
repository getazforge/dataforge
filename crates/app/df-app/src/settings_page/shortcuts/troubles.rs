//! What the keymap's problems say of one command.

use df_core::commands::commands;
use df_core::keymap::{Action, Desktop, Keymap, Problem};
use gpui_kit::SharedString;

pub(super) struct Troubles(Vec<Problem>);

impl Troubles {
    /// Those of `keymap` on the desktop the app runs on.
    pub fn of(keymap: &Keymap) -> Self {
        let reserved = Desktop::current().map_or(&[][..], Desktop::reserved);
        Self(keymap.problems(reserved))
    }

    /// Whether the keys of `action` always do something else.
    pub fn forbid(&self, action: Action) -> bool {
        self.fixed(action).is_some()
    }

    fn fixed(&self, action: Action) -> Option<&'static str> {
        self.0.iter().find_map(|problem| match *problem {
            Problem::Fixed { action: of, by, .. } if of == action => Some(by),
            _ => None,
        })
    }

    /// The commands that have keys of `action`.
    pub fn users(&self, action: Action) -> Vec<&'static str> {
        let users = self
            .0
            .iter()
            .filter_map(|problem| problem.clash_with(action));
        users.map(title).collect()
    }

    /// Who else has the keys of `action`; `None` when nobody does.
    pub fn text(&self, action: Action) -> Option<SharedString> {
        let users: Vec<_> = self
            .fixed(action)
            .into_iter()
            .chain(self.users(action))
            .collect();
        let used = (!users.is_empty()).then(|| format!("Used by {}", users.join(", ")));
        let is_reserved = |problem: &Problem| matches!(problem, Problem::Reserved { action: of, .. } if *of == action);
        let reserved = Desktop::current().filter(|_| self.0.iter().any(is_reserved));
        let reserved = reserved.map(|desktop| format!("Reserved by {}", desktop.label()));
        let text: Vec<String> = used.into_iter().chain(reserved).collect();
        (!text.is_empty()).then(|| text.join(" · ").into())
    }
}

/// The name of the command that `action` is.
pub(super) fn title(action: Action) -> &'static str {
    let command = commands()
        .iter()
        .find(|command| command.id() == action.id());
    // Every action is a command.
    command.map_or(action.id(), |command| command.title())
}
