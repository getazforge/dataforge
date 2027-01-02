use std::fmt;

/// The key of a chord, without its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Function(u8),
    Enter,
    Insert,
    Delete,
    Backspace,
    Space,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
}

impl Key {
    /// The keys written with a word.
    const NAMED: [(Self, &str); 13] = [
        (Self::Enter, "Enter"),
        (Self::Insert, "Insert"),
        (Self::Delete, "Delete"),
        (Self::Backspace, "Backspace"),
        (Self::Space, "Space"),
        (Self::Home, "Home"),
        (Self::End, "End"),
        (Self::PageUp, "PageUp"),
        (Self::PageDown, "PageDown"),
        (Self::Up, "Up"),
        (Self::Down, "Down"),
        (Self::Left, "Left"),
        (Self::Right, "Right"),
    ];

    /// The key called `name`, ignoring case: a character, `F5` or a word such as `Enter`.
    pub fn from_name(name: &str) -> Option<Self> {
        let mut chars = name.chars();
        if let (Some(char), None) = (chars.next(), chars.next()) {
            let printed = !char.is_whitespace() && !char.is_control();
            let mut upper = char.to_uppercase();
            // Some letters, such as ß, have two as their capital.
            let char = match (upper.next(), upper.next()) {
                (Some(upper), None) => upper,
                _ => char,
            };
            return printed.then_some(Self::Char(char));
        }
        if let Some(number) = name.strip_prefix(['F', 'f']) {
            let number = number.parse().ok().filter(|n| (1..=24).contains(n));
            return number.map(Self::Function);
        }
        let mut named = Self::NAMED.iter();
        named
            .find(|(_, word)| word.eq_ignore_ascii_case(name))
            .map(|(key, _)| *key)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Char(c) => write!(f, "{c}"),
            Self::Function(n) => write!(f, "F{n}"),
            named => {
                let word = Self::NAMED.iter().find(|(key, _)| key == named);
                f.write_str(word.map_or("", |(_, word)| word))
            }
        }
    }
}

pub(super) const MACOS: bool = cfg!(target_os = "macos");

/// macOS uses Command where the other systems use Ctrl.
const CTRL: &str = if MACOS { "Cmd+" } else { "Ctrl+" };

/// Modifiers held with one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// Command on macOS.
    pub ctrl: bool,
    /// The Control key of macOS; no chord of another system has it.
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

impl Chord {
    pub const fn plain(key: Key) -> Self {
        Self {
            ctrl: false,
            control: false,
            alt: false,
            shift: false,
            key,
        }
    }

    pub const fn ctrl(key: Key) -> Self {
        Self {
            ctrl: true,
            ..Self::plain(key)
        }
    }

    pub const fn control(key: Key) -> Self {
        Self {
            control: true,
            ..Self::plain(key)
        }
    }

    pub const fn alt(key: Key) -> Self {
        Self {
            alt: true,
            ..Self::plain(key)
        }
    }

    pub const fn shift(key: Key) -> Self {
        Self {
            shift: true,
            ..Self::plain(key)
        }
    }

    pub const fn ctrl_alt(key: Key) -> Self {
        Self {
            alt: true,
            ..Self::ctrl(key)
        }
    }

    pub const fn ctrl_shift(key: Key) -> Self {
        Self {
            shift: true,
            ..Self::ctrl(key)
        }
    }

    pub const fn alt_shift(key: Key) -> Self {
        Self {
            shift: true,
            ..Self::alt(key)
        }
    }

    /// Reads what `Display` writes, on this system or on another. Only macOS has the key
    /// called `Control`.
    fn parse(text: &str, mac: bool) -> Option<Self> {
        let mut chord = Self::plain(Key::Enter);
        let mut rest = text;
        while let Some((name, after)) = rest.split_once('+').filter(|(name, _)| !name.is_empty()) {
            match name {
                "Ctrl" | "Cmd" => chord.ctrl = true,
                "Control" if mac => chord.control = true,
                "Alt" => chord.alt = true,
                "Shift" => chord.shift = true,
                _ => return None,
            }
            rest = after;
        }
        chord.key = Key::from_name(rest)?;
        Some(chord)
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.control, "Control+"),
            (self.ctrl, CTRL),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if held {
                f.write_str(name)?;
            }
        }
        self.key.fmt(f)
    }
}

/// The keys of an action: one stroke, or two, one after the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub first: Chord,
    pub second: Option<Chord>,
}

impl Shortcut {
    /// Reads what `Display` writes, on this system or on another. `None` also for keys
    /// this system lacks, such as the Control of macOS outside it.
    pub fn parse(text: &str) -> Option<Self> {
        Self::parse_on(text, MACOS)
    }

    fn parse_on(text: &str, mac: bool) -> Option<Self> {
        let (first, second) = match text.split_once(' ') {
            Some((first, second)) => (first, Some(Chord::parse(second, mac)?)),
            None => (text, None),
        };
        let first = Chord::parse(first, mac)?;
        Some(Self { first, second })
    }

    pub fn strokes(self) -> impl Iterator<Item = Chord> {
        std::iter::once(self.first).chain(self.second)
    }

    /// Whether pressing one of the two also starts or completes the other.
    pub(super) fn overlaps(self, other: Self) -> bool {
        self.strokes().zip(other.strokes()).all(|(a, b)| a == b)
    }
}

impl From<Chord> for Shortcut {
    fn from(first: Chord) -> Self {
        Self {
            first,
            second: None,
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.first.fmt(f)?;
        self.second.map_or(Ok(()), |second| write!(f, " {second}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_read_as_it_is_written() {
        let keys = Key::NAMED.map(|(key, _)| key);
        let others = ['K', '+', '/', '&', 'Ñ', 'ß'].map(Key::Char);
        for key in keys.into_iter().chain(others).chain([Key::Function(12)]) {
            let held = [Chord::plain, Chord::control, Chord::ctrl_alt, Chord::shift];
            for first in held.map(|chord| chord(key)) {
                for second in [None, Some(Chord::ctrl(key)), Some(Chord::plain(key))] {
                    let shortcut = Shortcut { first, second };
                    let read = Shortcut::parse_on(&shortcut.to_string(), true);
                    assert_eq!(read, Some(shortcut));
                }
            }
        }
    }

    #[test]
    fn the_control_key_of_another_system_is_read_as_this_ones() {
        let expected = Some(Chord::ctrl(Key::Char('K')).into());
        assert_eq!(Shortcut::parse("Ctrl+K"), expected);
        assert_eq!(Shortcut::parse("Cmd+K"), expected);
    }

    #[test]
    fn only_macos_reads_the_control_key_and_ctrl_stays_command_there() {
        let space = Key::Space;
        for (text, mac, other) in [
            (
                "Ctrl+Space",
                Some(Chord::ctrl(space)),
                Some(Chord::ctrl(space)),
            ),
            ("Control+Space", Some(Chord::control(space)), None),
        ] {
            assert_eq!(Shortcut::parse_on(text, true), mac.map(Into::into));
            assert_eq!(Shortcut::parse_on(text, false), other.map(Into::into));
        }
        assert_eq!(Shortcut::parse_on("Ctrl+K Control+K", false), None);
    }

    #[test]
    fn what_is_no_shortcut_is_not_read() {
        for text in [
            "",
            " ",
            "Ctrl+",
            "Hyper+K",
            "Ctrl+Nope",
            "F0",
            "F99",
            "K ",
            "A B C",
        ] {
            assert_eq!(Shortcut::parse(text), None, "{text}");
        }
    }
}
