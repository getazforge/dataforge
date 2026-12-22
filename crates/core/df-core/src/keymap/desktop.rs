use super::{Chord, Key};

/// A desktop with a bundled scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Gnome,
    Kde,
    /// Any other X11 environment.
    Xwin,
    Windows,
}

impl Desktop {
    pub const ALL: [Self; 4] = [Self::Gnome, Self::Kde, Self::Xwin, Self::Windows];

    /// The name of the desktop's scheme.
    pub fn id(self) -> &'static str {
        match self {
            Self::Gnome => "gnome",
            Self::Kde => "kde",
            Self::Xwin => "xwin",
            Self::Windows => "windows",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|desktop| desktop.id() == id)
    }

    /// The desktop's name as people write it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Gnome => "GNOME",
            Self::Kde => "KDE",
            Self::Xwin => "XWin",
            Self::Windows => "Windows",
        }
    }

    /// Chords the desktop takes for itself with its default settings, so the
    /// application never receives them.
    pub fn reserved(self) -> &'static [Chord] {
        const fn alt_f(n: u8) -> Chord {
            Chord::alt(Key::Function(n))
        }
        const fn ctrl_f(n: u8) -> Chord {
            Chord::ctrl(Key::Function(n))
        }
        match self {
            Self::Gnome => const { &[alt_f(1), alt_f(2), alt_f(4), alt_f(7), alt_f(8), alt_f(10)] },
            Self::Kde => {
                const {
                    &[
                        alt_f(1),
                        alt_f(2),
                        alt_f(3),
                        alt_f(4),
                        alt_f(7),
                        // Virtual desktops 1 to 4.
                        ctrl_f(1),
                        ctrl_f(2),
                        ctrl_f(3),
                        ctrl_f(4),
                        // Screen lock.
                        Chord::ctrl_alt(Key::Char('L')),
                    ]
                }
            }
            Self::Xwin => &[],
            Self::Windows => const { &[alt_f(4)] },
        }
    }
}
