//! The commands behind the context menus and the command palette, as plain data. Nothing
//! here runs a command.

mod command;
mod destructive;
mod menu;
mod registry;
mod search;

pub use command::{Command, Group};
pub use menu::menu;
pub use registry::commands;
pub use search::{Match, search};
