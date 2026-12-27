//! The commands behind the main menu, the context menus and the command palette, as plain data. Nothing
//! here runs a command.

mod command;
mod destructive;
mod main_menu;
mod menu;
mod registry;
mod search;

pub use command::{Command, Group};
pub use main_menu::{Menu, main_menu};
pub use menu::menu;
pub use registry::commands;
pub use search::{Match, search};
