//! What every DataForge driver provides to the core, independent of the engine.

pub mod catalog;
pub mod config;
pub mod error;
pub mod key_value;
pub mod param;
pub mod property;
pub mod result;
pub mod session;

pub use catalog::{
    ColumnDefault, ColumnDefinition, ColumnInfo, ConstraintDefinition, ForeignKey, IdentityOptions,
    IndexDefinition, IndexInfo, KeyInfo, PartitionOf, ReferencingKey, RoutineEntry, RoutineKind,
    SchemaDefaults, SchemaObjects, SequenceDefinition, TableDefinition, TableDetails, TableEntry,
    TypeAttribute, TypeDefinition, TypeKind, ViewDefinition,
};
pub use config::{ConnectionConfig, Engine, SslMode};
pub use error::{DriverError, ErrorKind, ServerCertificate, character_position, line};
pub use key_value::{
    HashFieldEdit, KeyContent, KeyEntry, KeyKind, KeyPage, KeyValue, KeyValueStore, StreamEntry,
};
pub use param::Param;
pub use property::{Properties, Property, PropertyValues};
pub use result::{Column, ExecOutcome, Row, RowSet};
pub use session::{Canceller, Closer, RowStream, ServerInfo, Session};
