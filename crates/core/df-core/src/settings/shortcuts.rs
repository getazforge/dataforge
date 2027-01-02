//! The user's keys, kept as what they changed of the chosen scheme.

use super::Settings;
use crate::keymap::{Action, Desktop, Keymap, Shortcut};

impl Settings {
    /// The keys of every action: the scheme's, with the user's changes over them.
    pub fn keymap(&self, desktop: Option<Desktop>) -> Keymap {
        let scheme = Keymap::of_scheme(self.keymap_scheme, desktop);
        self.shortcuts.iter().fold(scheme, |keymap, (id, keys)| {
            let keys = keys.as_deref().map(Shortcut::parse);
            match (Action::from_id(id), keys) {
                (Some(action), None) => keymap.with(action, None),
                (Some(action), Some(Some(shortcut))) => keymap.with(action, Some(shortcut)),
                _ => keymap,
            }
        })
    }

    /// Gives `action` these keys, or none, and takes them from the actions that had them.
    pub fn set_shortcut(
        &mut self,
        action: Action,
        shortcut: Option<Shortcut>,
        desktop: Option<Desktop>,
    ) {
        let keymap = self.keymap(desktop).with(action, shortcut);
        let problems = keymap.problems(&[]);
        let losing = problems
            .iter()
            .filter_map(|problem| problem.clash_with(action));
        let scheme = Keymap::of_scheme(self.keymap_scheme, desktop);
        for (action, shortcut) in losing
            .map(|other| (other, None))
            .chain([(action, shortcut)])
        {
            let id = action.id().to_owned();
            if scheme.shortcut(action) == shortcut {
                self.shortcuts.remove(&id);
            } else {
                let keys = shortcut.map(|shortcut| shortcut.to_string());
                self.shortcuts.insert(id, keys);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{Chord, Key, Problem, Scheme};

    const KDE: Option<Desktop> = Some(Desktop::Kde);

    #[test]
    fn only_what_differs_from_the_scheme_is_kept() {
        let mut settings = Settings::default();
        let default = Keymap::base().shortcut(Action::Execute);
        let changed = Some(Chord::plain(Key::Function(9)).into());

        settings.set_shortcut(Action::Execute, changed, None);
        assert_eq!(settings.shortcuts.len(), 1);
        assert_eq!(settings.keymap(None).shortcut(Action::Execute), changed);
        settings.set_shortcut(Action::Execute, None, None);
        assert_eq!(settings.keymap(None).shortcut(Action::Execute), None);
        settings.set_shortcut(Action::Execute, default, None);
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn keys_are_taken_from_the_action_that_had_them() {
        let mut settings = Settings::default();
        let taken = Keymap::base().shortcut(Action::Find);

        settings.set_shortcut(Action::Refresh, taken, None);

        let keymap = settings.keymap(None);
        assert_eq!(keymap.shortcut(Action::Refresh), taken);
        assert_eq!(keymap.shortcut(Action::Find), None);
    }

    #[test]
    fn keys_saved_before_a_command_had_them_by_default_are_kept_and_reported() {
        let taken = Keymap::base().shortcut(Action::Explorer);
        let saved = taken.map(|keys| keys.to_string());
        let settings = Settings {
            shortcuts: [("execute".to_owned(), saved)].into(),
            ..Settings::default()
        };

        let keymap = settings.keymap(None);

        assert_eq!(keymap.shortcut(Action::Execute), taken);
        let clash = |problem: &Problem| problem.clash_with(Action::Execute);
        let clashes: Vec<_> = keymap.problems(&[]).iter().filter_map(clash).collect();
        assert_eq!(clashes, [Action::Explorer]);
    }

    #[test]
    fn keys_saved_before_the_grid_cut_with_them_are_kept_and_reported() {
        let settings = Settings {
            shortcuts: [("delete_rows".to_owned(), Some("Ctrl+X".to_owned()))].into(),
            ..Settings::default()
        };

        let keymap = settings.keymap(None);

        let chord = Chord::ctrl(Key::Char('X'));
        assert_eq!(keymap.shortcut(Action::DeleteRows), Some(chord.into()));
        let action = Action::DeleteRows;
        let by = "Cut";
        assert_eq!(keymap.problems(&[]), [Problem::Fixed { action, chord, by }]);
    }

    #[test]
    fn the_changes_stay_over_another_scheme() {
        let mut settings = Settings::default();
        settings.set_shortcut(Action::Execute, None, KDE);
        settings.keymap_scheme = Scheme::Desktop;

        let expected = Keymap::for_desktop(Desktop::Kde).with(Action::Execute, None);
        assert_eq!(settings.keymap(KDE), expected);
        assert_eq!(
            settings.keymap(None),
            Keymap::base().with(Action::Execute, None)
        );
    }

    #[test]
    fn what_a_later_version_wrote_is_ignored_and_kept() {
        let later = [
            ("from_later".to_owned(), None),
            ("execute".to_owned(), Some("Hyper+K".to_owned())),
        ];
        let mut settings = Settings {
            shortcuts: later.clone().into(),
            ..Settings::default()
        };
        assert_eq!(settings.keymap(None), Keymap::base());

        settings.set_shortcut(Action::Find, None, None);
        for (id, keys) in later {
            assert_eq!(settings.shortcuts[&id], keys);
        }
    }
}
