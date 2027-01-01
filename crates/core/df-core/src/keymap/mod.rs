//! Keyboard shortcuts as plain data: one default keymap and, for each desktop, the
//! scheme that moves only the bindings the desktop would swallow.

mod action;
mod chord;
mod desktop;
pub(crate) mod fixed;
mod scheme;

pub use action::Action;
pub use chord::{Chord, Key, Shortcut};
pub use desktop::Desktop;
pub use scheme::{Keymap, Problem, Scheme};
