//! What every DataForge driver provides to the core, independent of the engine.

pub mod catalog;
pub mod config;
pub mod error;
pub mod result;
pub mod session;

pub use catalog::{
    ColumnInfo, ForeignKey, IndexDefinition, IndexInfo, KeyInfo, SchemaObjects, TableDetails,
    TableEntry, ViewDefinition,
};
pub use config::{ConnectionConfig, Engine, SslMode};
pub use error::{DriverError, ErrorKind};
pub use result::{Column, ExecOutcome, Row, RowSet};
pub use session::{Canceller, Closer, RowStream, ServerInfo, Session};
