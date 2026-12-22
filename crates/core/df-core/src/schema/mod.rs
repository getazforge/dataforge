//! Changes to the database structure. Each one is shown as the exact SQL it will run,
//! and nothing is sent until the user confirms it.

mod actions;
mod create;

pub use actions::{Confirmation, TableAction};
pub use create::CreateConfirmation;
pub use df_sql::ddl::{Column, ForeignKey, Index, TableDesign};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmAnswer {
    Run,
    Cancel,
}
