//! What has the focus, for the main menu and the palette to act on once they have given it
//! back: undo, redo and the clipboard's commands go to the text or the cells that have it.

use df_core::commands::Command;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{AnyInputState, Copy, Cut, Paste, Redo, Undo};
use gpui_kit::*;

use crate::grid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
}

impl EditCommand {
    pub fn of(command: &Command) -> Option<Self> {
        Some(match command.id() {
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "cut" => Self::Cut,
            "copy" => Self::Copy,
            "paste" => Self::Paste,
            _ => return None,
        })
    }

    /// What the view that has the focus is sent: the text's own actions, which a grid takes
    /// too.
    pub fn action(self) -> Box<dyn Action> {
        match self {
            Self::Undo => Box::new(Undo),
            Self::Redo => Box::new(Redo),
            Self::Cut => Box::new(Cut),
            Self::Copy => Box::new(Copy),
            Self::Paste => Box::new(Paste),
        }
    }
}

/// The view that has the focus, and its text if it is one.
pub struct Focus {
    pub handle: Option<FocusHandle>,
    text: Option<AnyInputState>,
}

impl Focus {
    pub fn now(window: &mut Window, cx: &mut App) -> Self {
        Self {
            handle: window.focused(cx),
            text: window.focused_input(cx),
        }
    }

    pub fn takes(&self, window: &Window, cx: &App) -> Takes {
        let Some(handle) = &self.handle else {
            return Takes::default();
        };
        let grid = grid::Takes::of(Some(handle), window, cx);
        // Every text copies, so one that does not has left the window.
        let is_shown = window.is_action_available_in(&Copy, handle, cx);
        let text = self.text.as_ref().and_then(|text| TextTakes::of(text, cx));
        let text = text.map(|text| {
            // A cell's editor closes when it loses the focus, as it does to a menu.
            let closes = grid.cells && text.edit;
            if is_shown && !closes {
                text
            } else {
                TextTakes::default()
            }
        });
        Takes { grid, text }
    }
}

/// Which commands the view that has the focus takes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Takes {
    pub grid: grid::Takes,
    /// `None` when the focus is not in a text.
    text: Option<TextTakes>,
}

#[derive(Clone, Copy, Debug, Default)]
struct TextTakes {
    edit: bool,
    /// Something is selected, and it is not a password.
    copy: bool,
}

impl TextTakes {
    fn of(text: &AnyInputState, cx: &App) -> Option<Self> {
        let (edit, copy) = match text {
            AnyInputState::Input(text) => {
                let text = text.read(cx);
                (text.is_editable(), text.is_copyable())
            }
            AnyInputState::Textarea(text) => {
                let text = text.read(cx);
                (text.is_editable(), text.is_copyable())
            }
            AnyInputState::Editor(text) => {
                let text = text.read(cx);
                (text.is_editable(), text.is_copyable())
            }
            AnyInputState::Otp(_) => return None,
        };
        Some(Self { edit, copy })
    }
}

impl Takes {
    /// A grid has no undo history.
    pub fn accept(self, command: EditCommand) -> bool {
        match (command, self.text) {
            (EditCommand::Cut, Some(text)) => text.edit && text.copy,
            (EditCommand::Copy, Some(text)) => text.copy,
            // The text does not tell whether its history is empty.
            (EditCommand::Undo | EditCommand::Redo, text) => text.is_some_and(|text| text.edit),
            (EditCommand::Paste, Some(text)) => text.edit,
            (EditCommand::Paste, None) => self.grid.paste,
            (EditCommand::Cut, None) => self.grid.cut,
            (EditCommand::Copy, None) => self.grid.copy,
        }
    }
}
