//! The menu bar at the top of the window: the core's main menu. An item runs, and is
//! enabled, as the same command in the palette.

mod bar;
mod items;
#[cfg(test)]
mod tests;

pub use bar::main_menu;
