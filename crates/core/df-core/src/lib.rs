//! DataForge's core, with no UI dependency. Each tab or tree owns its own session, so
//! browsing never waits for a running query (ARCHITECTURE §5).
//!
//! The command/event boundary and the session actors arrive with the UI (after O-02);
//! until then these types are driven directly, as the conformance harness does.

mod affinity;
pub mod ai;
pub mod commands;
pub mod compare;
pub mod completion;
pub mod config_dir;
pub mod connection;
pub mod connection_form;
pub mod csv_format;
pub mod ddl_source;
pub mod definition;
pub mod diagnostics;
pub mod diagram;
pub mod documentation;
pub mod dump;
pub mod editor;
pub mod error;
pub mod explorer;
pub mod export;
pub mod format;
pub mod generate;
pub mod goto;
pub mod grid;
pub mod import;
mod json_file;
pub mod keymap;
pub mod keys;
pub mod new_object;
pub mod plan;
pub mod query;
pub mod schema;
pub mod settings;
#[cfg(test)]
mod test_session;
pub mod transfer;
pub mod usages;
pub mod value_panel;
pub mod workspace;

pub use compare::{
    ComparedTable, Comparison, Difference, NotCompared, compare_ddl, compare_schemas,
};
pub use connection::{
    BundledDriver, ConnectionProfile, OpenSessions, SessionId, SessionInfo, bundled_drivers,
    driver_properties, open_session, test_connection,
};
pub use csv_format::{CsvFormat, CsvFormatError};
pub use ddl_source::{DdlCatalog, DdlMapping, DdlSource};
pub use df_driver_api::ServerInfo;
pub use diagram::{
    Diagram, DiagramCloseOutcome, DiscardAnswer, DiscardPrompt, Loss, NodeAction, Note, Position,
    TableEdit,
};
pub use error::CoreError;
pub use explorer::Explorer;
pub use forge_ssh::{SshAuth, SshConfig, SshError, UnknownHostKey};
pub use format::Format;
pub use generate::{schema_ddl, table_ddl, view_ddl};
pub use goto::{ObjectIndex, ObjectKind, ObjectPath};
pub use grid::TableGrid;
pub use keys::KeyBrowser;
pub use new_object::NewObject;
pub use query::{
    CloseAnswer, CloseOutcome, ClosePrompt, Isolation, OnError, ParamValues, QueryTab, ScriptMode,
    ScriptRun, StatementResult, TxEnd, TxMode, TxState, home_schema, isolation_levels,
};
pub use schema::{
    Column, ColumnId, ConfirmAnswer, Confirmation, Constraint, DbObject, DraftCheck, DraftColumn,
    DraftForeignKey, DraftIndex, DraftKey, DraftPair, Field, ForeignKey, Identity, Index,
    ObjectAction, OnServer, Part, Problem, ReferentialAction, ScriptConfirmation, Status,
    TableChange, TableDesign, TableDraft, TableKey, ViewChange, column_types, referential_actions,
};
pub use settings::{Setting, Settings, SettingsError, SettingsStore};
pub use value_panel::ValuePanel;
pub use workspace::{
    AfterClose, Caret, DiffLine, HistoryEntry, HistoryOutcome, LayoutError, LayoutStore,
    ListedLayout, LocalHistory, QueryHistory, RecentProject, Revision, SavedTab, WorkspaceError,
    WorkspaceStore, after_close,
};
