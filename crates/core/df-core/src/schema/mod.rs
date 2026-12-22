//! Changes to the database structure. Each one is shown as the exact SQL it will run,
//! and nothing is sent until the user confirms it.

mod actions;
mod alter;
mod create;
mod script;

pub use actions::{Confirmation, TableAction};
pub use alter::TableChange;
pub use df_sql::ddl::{Column, ForeignKey, Index, TableDesign};
pub use script::ScriptConfirmation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmAnswer {
    Run,
    Cancel,
}
