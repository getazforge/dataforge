//! Changes to the database structure. Each one is shown as the exact SQL it will run,
//! and nothing is sent until the user confirms it.

mod actions;
mod alter;
mod create;
pub(crate) mod dialect;
mod draft;
mod index;
mod routine;
mod script;
mod types;
mod view;

pub use actions::{Confirmation, DbObject, ObjectAction};
pub use alter::TableChange;
pub use df_sql::ddl::{
    Column, Constraint, ForeignKey, Identity, Index, ReferentialAction, TableDesign, TableKey,
};
pub(crate) use dialect::postgres_only;
pub use dialect::{engine_of, of as dialect_of};
pub(crate) use draft::read_identity;
pub use draft::{
    ColumnId, DraftCheck, DraftColumn, DraftForeignKey, DraftIndex, DraftKey, DraftPair, Field,
    OnServer, Part, Problem, Status, TableDraft,
};
pub(crate) use index::create_statement;
pub use script::ScriptConfirmation;
pub use types::{column_types, referential_actions};
pub use view::ViewChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmAnswer {
    Run,
    Cancel,
}
