//! DataForge's core, with no UI dependency. Each tab or tree owns its own session, so
//! browsing never waits for a running query (ARCHITECTURE §5).
//!
//! The command/event boundary and the session actors arrive with the UI (after O-02);
//! until then these types are driven directly, as the conformance harness does.

pub mod connection;
pub mod diagram;
pub mod error;
pub mod explorer;
pub mod export;
pub mod format;
pub mod grid;
pub mod import;
pub mod query;
pub mod schema;

pub use connection::{
    ConnectionProfile, OpenSessions, SessionId, SessionInfo, open_session, test_connection,
};
pub use df_driver_api::ServerInfo;
pub use diagram::{
    Diagram, DiagramCloseOutcome, DiscardAnswer, DiscardPrompt, Loss, NodeAction, Note, Position,
    TableEdit,
};
pub use error::CoreError;
pub use explorer::Explorer;
pub use format::Format;
pub use grid::TableGrid;
pub use query::{
    CloseAnswer, CloseOutcome, ClosePrompt, OnError, ParamValues, QueryTab, ScriptMode, ScriptRun,
    StatementResult, TxEnd, TxMode, TxState,
};
pub use schema::{
    Column, ConfirmAnswer, Confirmation, ForeignKey, Index, ScriptConfirmation, TableAction,
    TableChange, TableDesign,
};
