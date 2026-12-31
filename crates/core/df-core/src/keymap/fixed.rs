//! The keys no action can have, because the text or the grid that has the focus needs them.

use super::{Chord, Key};

const REDO: Chord = if cfg!(target_os = "macos") {
    Chord::ctrl_shift(Key::Char('Z'))
} else {
    Chord::ctrl(Key::Char('Y'))
};

const IN_TEXT: [(Chord, &str); 9] = [
    (Chord::ctrl(Key::Char('C')), "Copy"),
    (Chord::ctrl(Key::Char('X')), "Cut"),
    (Chord::ctrl(Key::Char('V')), "Paste"),
    (Chord::ctrl(Key::Char('A')), "Select all"),
    (Chord::ctrl(Key::Char('Z')), "Undo"),
    (REDO, "Redo"),
    (Chord::ctrl(Key::Char(']')), "Indent"),
    (Chord::ctrl(Key::Char('[')), "Unindent"),
    (Chord::ctrl_alt(Key::Char('E')), "Query history"),
];

const IN_GRID: [(Chord, &str); 2] = [
    (Chord::ctrl(Key::Char('C')), "Copy"),
    (Chord::ctrl_alt(Key::Char('N')), "Set NULL"),
];

/// What `chord` always does, in the table grid or everywhere else.
pub(super) fn use_of(chord: Chord, in_grid: bool) -> Option<&'static str> {
    let (listed, basic) = match in_grid {
        true => (&IN_GRID[..], moves_in_grid(chord)),
        false => (&IN_TEXT[..], edits_text(chord)),
    };
    let listed = listed.iter().find(|(fixed, _)| *fixed == chord);
    let basic = basic.then_some("Typing and navigation");
    listed.map(|(_, name)| *name).or(basic)
}

fn moves_in_grid(
    Chord {
        ctrl,
        alt,
        shift,
        key,
    }: Chord,
) -> bool {
    let free = match key {
        Key::Function(_) | Key::Insert | Key::Delete | Key::Backspace => true,
        Key::Enter => shift,
        _ => false,
    };
    !ctrl && !alt && !free
}

fn edits_text(
    Chord {
        ctrl,
        alt,
        shift,
        key,
    }: Chord,
) -> bool {
    match key {
        Key::Function(_) | Key::Insert => false,
        Key::Left | Key::Right | Key::Home | Key::End | Key::Delete | Key::Backspace => true,
        // Both together add a caret, and so does Shift with one of them.
        Key::Up | Key::Down => ctrl == alt || shift,
        Key::Char(_) | Key::Enter | Key::Space | Key::PageUp | Key::PageDown => !ctrl && !alt,
    }
}
