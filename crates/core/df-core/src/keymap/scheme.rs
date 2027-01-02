use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::chord::MACOS;
use super::fixed::use_of;
use super::{Action, Chord, Desktop, Key, Shortcut};

/// DataForge's keymap before any desktop has its say.
const DEFAULT: [(Action, Chord); 36] = [
    (Action::Execute, Chord::ctrl(Key::Enter)),
    (Action::Refresh, Chord::ctrl(Key::Function(5))),
    (Action::OpenData, Chord::plain(Key::Function(4))),
    (Action::EditTable, Chord::ctrl(Key::Function(6))),
    (Action::ReformatCode, Chord::ctrl_alt(Key::Char('L'))),
    (Action::FindObject, Chord::ctrl(Key::Char('N'))),
    (Action::New, Chord::alt(Key::Insert)),
    (Action::FindUsages, Chord::alt(Key::Function(7))),
    (Action::FindAction, Chord::ctrl_shift(Key::Char('P'))),
    (Action::ToggleLineComment, Chord::ctrl(Key::Char('/'))),
    (Action::DuplicateLine, Chord::ctrl(Key::Char('D'))),
    (Action::JoinLines, Chord::ctrl_shift(Key::Char('J'))),
    (Action::ToggleCase, Chord::ctrl_shift(Key::Char('U'))),
    (Action::Complete, complete(MACOS)),
    (Action::Settings, Chord::ctrl_alt(Key::Char('S'))),
    (Action::Find, Chord::ctrl(Key::Char('F'))),
    (Action::Replace, Chord::ctrl(Key::Char('R'))),
    (Action::AddRow, Chord::alt(Key::Insert)),
    (Action::CloneRow, Chord::ctrl(Key::Char('D'))),
    (Action::DeleteRows, Chord::ctrl(Key::Char('Y'))),
    (Action::RevertSelected, Chord::ctrl_alt(Key::Char('Z'))),
    (Action::Submit, Chord::ctrl(Key::Enter)),
    (Action::GoToDefinition, Chord::ctrl(Key::Char('B'))),
    (Action::ManageColumns, Chord::ctrl(Key::Function(12))),
    (Action::Quit, Chord::ctrl(Key::Char('Q'))),
    (Action::RecordView, Chord::ctrl_shift(Key::Enter)),
    (Action::QuickDocumentation, Chord::plain(Key::Function(1))),
    (Action::FullTextSearch, Chord::ctrl_shift(Key::Char('F'))),
    (Action::MoveToFolder, Chord::plain(Key::Function(6))),
    (Action::ToggleBookmark, Chord::plain(Key::Function(11))),
    (Action::GoToRelated, Chord::ctrl_shift(Key::Char('B'))),
    (Action::GoToRow, Chord::ctrl(Key::Char('G'))),
    (Action::ValuePanel, Chord::shift(Key::Enter)),
    (Action::Explorer, tool_window('1')),
    (Action::Files, tool_window('2')),
    (Action::Output, tool_window('3')),
];

/// The keys of Complete code. On macOS Command+Space opens Spotlight.
const fn complete(mac: bool) -> Chord {
    if mac {
        Chord::control(Key::Space)
    } else {
        Chord::ctrl(Key::Space)
    }
}

/// The keys of a tool window. On macOS Alt is Option, which types a character with a digit.
const fn tool_window(digit: char) -> Chord {
    if MACOS {
        Chord::ctrl(Key::Char(digit))
    } else {
        Chord::alt(Key::Char(digit))
    }
}

/// What an action moves to where a desktop reserves its default chord.
const ALTERNATIVES: [(Action, Chord); 2] = [
    (Action::FindUsages, Chord::alt_shift(Key::Function(7))),
    (Action::ReformatCode, Chord::alt_shift(Key::Char('L'))),
];

/// The keymap the user's changes start from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    #[default]
    Default,
    /// The one of the desktop the app runs on.
    Desktop,
}

/// Why a keymap cannot be used on a desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("{} has no shortcut", .0.id())]
    Unbound(Action),
    #[error("{} is on {chord}, which the desktop reserves", .action.id())]
    Reserved { action: Action, chord: Chord },
    #[error("{} is on {chord}, which is always {by}", .action.id())]
    Fixed {
        action: Action,
        chord: Chord,
        by: &'static str,
    },
    /// The keys are the first's; the second's may be the same or only start alike.
    #[error("{} and {} are both on {shortcut}", .first.id(), .second.id())]
    Duplicate {
        first: Action,
        second: Action,
        shortcut: Shortcut,
    },
}

impl Problem {
    /// The action that has keys of `action`.
    pub fn clash_with(&self, action: Action) -> Option<Action> {
        match *self {
            Self::Duplicate { first, second, .. } if first == action => Some(second),
            Self::Duplicate { first, second, .. } if second == action => Some(first),
            _ => None,
        }
    }
}

/// The keys of each action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap(BTreeMap<Action, Shortcut>);

impl Keymap {
    /// The default keymap.
    pub fn base() -> Self {
        Self(DEFAULT.map(|(action, chord)| (action, chord.into())).into())
    }

    /// The scheme bundled for a desktop.
    pub fn for_desktop(desktop: Desktop) -> Self {
        Self::base().avoiding(desktop.reserved(), &ALTERNATIVES)
    }

    /// A scheme on `desktop`, if the app runs on one that has its own.
    pub fn of_scheme(scheme: Scheme, desktop: Option<Desktop>) -> Self {
        match (scheme, desktop) {
            (Scheme::Desktop, Some(desktop)) => Self::for_desktop(desktop),
            _ => Self::base(),
        }
    }

    pub fn shortcut(&self, action: Action) -> Option<Shortcut> {
        self.0.get(&action).copied()
    }

    /// The same keymap with `action` on `shortcut`, or on no keys.
    pub fn with(mut self, action: Action, shortcut: Option<Shortcut>) -> Self {
        match shortcut {
            Some(shortcut) => self.0.insert(action, shortcut),
            None => self.0.remove(&action),
        };
        self
    }

    /// Moves each binding on a reserved chord to its alternative and keeps the rest.
    /// A binding with no alternative is dropped, so that `problems` reports it.
    fn avoiding(mut self, reserved: &[Chord], alternatives: &[(Action, Chord)]) -> Self {
        self.0.retain(|action, shortcut| {
            if !reserved.contains(&shortcut.first) {
                return true;
            }
            let alternative = alternatives.iter().find(|(a, _)| a == action);
            if let Some((_, other)) = alternative {
                *shortcut = (*other).into();
            }
            alternative.is_some()
        });
        self
    }

    /// Every action without a shortcut, every reserved or fixed chord in use and all keys
    /// given to two actions of the same place: the grid's may repeat another's.
    pub fn problems(&self, reserved: &[Chord]) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut taken: Vec<(Action, Shortcut)> = Vec::new();
        for action in Action::ALL {
            let Some(shortcut) = self.shortcut(action) else {
                problems.push(Problem::Unbound(action));
                continue;
            };
            let reserved = shortcut.strokes().filter(|chord| reserved.contains(chord));
            problems.extend(reserved.map(|chord| Problem::Reserved { action, chord }));
            let (chord, in_grid) = (shortcut.first, action.in_table_grid());
            if let Some(by) = use_of(chord, in_grid) {
                problems.push(Problem::Fixed { action, chord, by });
            }
            let same = |(other, keys): &&(Action, Shortcut)| {
                keys.overlaps(shortcut) && other.in_table_grid() == in_grid
            };
            let clashes = taken.iter().filter(same);
            problems.extend(clashes.map(|&(first, shortcut)| Problem::Duplicate {
                first,
                second: action,
                shortcut,
            }));
            taken.push((action, shortcut));
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT_F7: Chord = Chord::alt(Key::Function(7));
    const ALT_SHIFT_F7: Chord = Chord::alt_shift(Key::Function(7));

    #[test]
    fn the_tool_windows_are_on_command_on_macos_and_on_alt_elsewhere() {
        let held = match cfg!(target_os = "macos") {
            true => Chord::ctrl,
            false => Chord::alt,
        };
        for (action, digit) in [
            (Action::Explorer, '1'),
            (Action::Files, '2'),
            (Action::Output, '3'),
        ] {
            let expected = held(Key::Char(digit)).into();
            assert_eq!(Keymap::base().shortcut(action), Some(expected));
        }
    }

    #[test]
    fn completion_is_on_control_on_macos_and_on_ctrl_elsewhere() {
        for (mac, chord) in [
            (true, Chord::control(Key::Space)),
            (false, Chord::ctrl(Key::Space)),
        ] {
            assert_eq!(complete(mac), chord);
            let keymap = Keymap::base().with(Action::Complete, Some(chord.into()));
            assert_eq!(keymap.problems(&[]), [], "{chord}");
        }
    }

    #[test]
    fn a_colliding_binding_is_replaced_and_the_others_are_inherited() {
        let scheme = Keymap::base().avoiding(&[ALT_F7], &ALTERNATIVES);
        assert_eq!(
            scheme.shortcut(Action::FindUsages),
            Some(ALT_SHIFT_F7.into())
        );
        for action in Action::ALL {
            if action != Action::FindUsages {
                assert_eq!(scheme.shortcut(action), Keymap::base().shortcut(action));
            }
        }
    }

    #[test]
    fn a_collision_without_an_alternative_leaves_the_action_unreachable() {
        let reserved = [Chord::plain(Key::Function(4))];
        let scheme = Keymap::base().avoiding(&reserved, &ALTERNATIVES);
        assert_eq!(
            scheme.problems(&reserved),
            [Problem::Unbound(Action::OpenData)]
        );
    }

    #[test]
    fn a_reserved_chord_and_a_chord_used_twice_are_reported() {
        let mut keymap = Keymap::base();
        keymap.0.insert(Action::Refresh, ALT_F7.into());
        assert_eq!(
            keymap.problems(&[ALT_F7]),
            [
                Problem::Reserved {
                    action: Action::Refresh,
                    chord: ALT_F7
                },
                Problem::Reserved {
                    action: Action::FindUsages,
                    chord: ALT_F7
                },
                Problem::Duplicate {
                    first: Action::Refresh,
                    second: Action::FindUsages,
                    shortcut: ALT_F7.into()
                },
            ]
        );
    }

    #[test]
    fn the_grid_shares_chords_with_the_rest_but_not_among_its_own() {
        let mut keymap = Keymap::base();
        for (grid, other) in [
            (Action::AddRow, Action::New),
            (Action::CloneRow, Action::DuplicateLine),
            (Action::Submit, Action::Execute),
        ] {
            assert_eq!(keymap.shortcut(grid), keymap.shortcut(other));
        }
        assert_eq!(keymap.problems(&[]), []);

        let shortcut = Chord::ctrl(Key::Char('Y')).into();
        keymap.0.insert(Action::CloneRow, shortcut);
        assert_eq!(
            keymap.problems(&[]),
            [Problem::Duplicate {
                first: Action::CloneRow,
                second: Action::DeleteRows,
                shortcut,
            }]
        );
    }

    #[test]
    fn two_strokes_clash_with_what_they_start_with_and_with_each_other_only_if_equal() {
        let ctrl = |c| Chord::ctrl(Key::Char(c));
        let two = |second| Shortcut {
            first: ctrl('K'),
            second: Some(second),
        };
        let (one, other) = (two(ctrl('S')), two(Chord::plain(Key::Char('T'))));
        let keymap = Keymap::base()
            .with(Action::Execute, Some(one))
            .with(Action::Refresh, Some(other));
        assert_eq!(keymap.problems(&[]), []);

        let keymap = keymap.with(Action::Find, Some(ctrl('K').into()));
        let problems = keymap.problems(&[]);
        let clashes: Vec<_> = problems
            .iter()
            .filter_map(|problem| problem.clash_with(Action::Find))
            .collect();
        assert_eq!(clashes, [Action::Execute, Action::Refresh]);
        assert_eq!(problems.len(), 2);
    }

    #[test]
    fn the_keys_of_the_text_and_of_the_grid_are_not_free() {
        let fixed = |action, chord: Chord| {
            let problems = Keymap::base()
                .with(action, Some(chord.into()))
                .problems(&[]);
            let by = |problem: &Problem| match problem {
                Problem::Fixed { by, .. } => Some(*by),
                _ => None,
            };
            problems.iter().find_map(by)
        };
        let typing = Some("Typing and navigation");
        let copy = Chord::ctrl(Key::Char('C'));
        let delete = Chord::plain(Key::Delete);
        for (chord, in_text, in_grid) in [
            (copy, Some("Copy"), Some("Copy")),
            (Chord::control(Key::Char('A')), typing, None),
            (Chord::control(Key::Space), None, None),
            (Chord::ctrl(Key::Char('Z')), Some("Undo"), None),
            (Chord::shift(Key::Char('K')), typing, typing),
            (delete, typing, None),
            (Chord::alt(Key::Up), None, None),
            (Chord::plain(Key::Function(9)), None, None),
        ] {
            assert_eq!(fixed(Action::Execute, chord), in_text, "{chord}");
            assert_eq!(fixed(Action::DeleteRows, chord), in_grid, "{chord}");
        }
    }

    #[test]
    fn every_bundled_scheme_is_usable_on_its_desktop() {
        for desktop in Desktop::ALL {
            let problems = Keymap::for_desktop(desktop).problems(desktop.reserved());
            assert!(problems.is_empty(), "{}: {problems:?}", desktop.id());
        }
    }

    #[test]
    fn schemes_differ_from_the_default_as_the_desktops_require() {
        let chords = |action| Desktop::ALL.map(|d| Keymap::for_desktop(d).shortcut(action));
        let alt_f7 = Some(ALT_F7.into());
        let moved = Some(ALT_SHIFT_F7.into());
        assert_eq!(chords(Action::FindUsages), [moved, moved, alt_f7, alt_f7]);
        let format = Some(Chord::ctrl_alt(Key::Char('L')).into());
        let kde = Some(Chord::alt_shift(Key::Char('L')).into());
        assert_eq!(chords(Action::ReformatCode), [format, kde, format, format]);
    }
}
