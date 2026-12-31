use std::collections::BTreeMap;

use super::{Action, Chord, Desktop, Key};

/// DataForge's keymap before any desktop has its say.
const DEFAULT: [(Action, Chord); 31] = [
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
    (Action::ValuePanel, Chord::shift(Key::Enter)),
];

/// What an action moves to where a desktop reserves its default chord.
const ALTERNATIVES: [(Action, Chord); 2] = [
    (Action::FindUsages, Chord::alt_shift(Key::Function(7))),
    (Action::ReformatCode, Chord::alt_shift(Key::Char('L'))),
];

/// Why a keymap cannot be used on a desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("{} has no shortcut", .0.id())]
    Unbound(Action),
    #[error("{} is on {chord}, which the desktop reserves", .action.id())]
    Reserved { action: Action, chord: Chord },
    #[error("{} and {} are both on {chord}", .first.id(), .second.id())]
    Duplicate {
        first: Action,
        second: Action,
        chord: Chord,
    },
}

/// The chord of each action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap(BTreeMap<Action, Chord>);

impl Keymap {
    /// The default keymap.
    pub fn base() -> Self {
        Self(BTreeMap::from(DEFAULT))
    }

    /// The scheme bundled for a desktop.
    pub fn for_desktop(desktop: Desktop) -> Self {
        Self::base().avoiding(desktop.reserved(), &ALTERNATIVES)
    }

    pub fn chord(&self, action: Action) -> Option<Chord> {
        self.0.get(&action).copied()
    }

    /// Moves each binding on a reserved chord to its alternative and keeps the rest.
    /// A binding with no alternative is dropped, so that `problems` reports it.
    fn avoiding(mut self, reserved: &[Chord], alternatives: &[(Action, Chord)]) -> Self {
        self.0.retain(|action, chord| {
            if !reserved.contains(chord) {
                return true;
            }
            let alternative = alternatives.iter().find(|(a, _)| a == action);
            if let Some((_, other)) = alternative {
                *chord = *other;
            }
            alternative.is_some()
        });
        self
    }

    /// Every action without a shortcut, every reserved chord in use and every chord
    /// given to two actions of the same place: the grid's may repeat another's.
    pub fn problems(&self, reserved: &[Chord]) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut taken: Vec<(Action, Chord)> = Vec::new();
        for action in Action::ALL {
            let Some(chord) = self.chord(action) else {
                problems.push(Problem::Unbound(action));
                continue;
            };
            if reserved.contains(&chord) {
                problems.push(Problem::Reserved { action, chord });
            }
            let same = |(other, c): &&(Action, Chord)| {
                *c == chord && other.in_table_grid() == action.in_table_grid()
            };
            if let Some((first, _)) = taken.iter().find(same) {
                problems.push(Problem::Duplicate {
                    first: *first,
                    second: action,
                    chord,
                });
            }
            taken.push((action, chord));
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
    fn a_colliding_binding_is_replaced_and_the_others_are_inherited() {
        let scheme = Keymap::base().avoiding(&[ALT_F7], &ALTERNATIVES);
        assert_eq!(scheme.chord(Action::FindUsages), Some(ALT_SHIFT_F7));
        for action in Action::ALL {
            if action != Action::FindUsages {
                assert_eq!(scheme.chord(action), Keymap::base().chord(action));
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
        keymap.0.insert(Action::Refresh, ALT_F7);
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
                    chord: ALT_F7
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
            assert_eq!(keymap.chord(grid), keymap.chord(other));
        }
        assert_eq!(keymap.problems(&[]), []);

        let chord = Chord::ctrl(Key::Char('Y'));
        keymap.0.insert(Action::CloneRow, chord);
        assert_eq!(
            keymap.problems(&[]),
            [Problem::Duplicate {
                first: Action::CloneRow,
                second: Action::DeleteRows,
                chord,
            }]
        );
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
        let chords = |action| Desktop::ALL.map(|d| Keymap::for_desktop(d).chord(action));
        let alt_f7 = Some(ALT_F7);
        let moved = Some(ALT_SHIFT_F7);
        assert_eq!(chords(Action::FindUsages), [moved, moved, alt_f7, alt_f7]);
        let format = Some(Chord::ctrl_alt(Key::Char('L')));
        let kde = Some(Chord::alt_shift(Key::Char('L')));
        assert_eq!(chords(Action::ReformatCode), [format, kde, format, format]);
    }
}
