//! Database objects as the explorer shows them. Listing a schema returns names only;
//! details load per table when it is expanded (EXP-008).

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaObjects {
    /// Top-level tables; partitions appear under their parent.
    pub tables: Vec<TableEntry>,
    pub views: Vec<String>,
    pub materialized_views: Vec<String>,
    /// Functions and procedures.
    pub routines: Vec<RoutineEntry>,
}

/// One routine; each overload has an entry of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutineEntry {
    pub name: String,
    pub kind: RoutineKind,
    /// The identity arguments exactly as PostgreSQL's `pg_get_function_identity_arguments`
    /// prints them (`integer, text`), argument names included when the routine has them.
    /// Empty on engines without overloads.
    pub arguments: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineKind {
    Function,
    Procedure,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableEntry {
    pub name: String,
    /// Empty unless the table is partitioned.
    pub partitions: Vec<String>,
    pub partitioned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDetails {
    pub columns: Vec<ColumnInfo>,
    /// Primary key and unique constraints.
    pub keys: Vec<KeyInfo>,
    pub foreign_keys: Vec<ForeignKey>,
    pub indexes: Vec<IndexInfo>,
    /// A hidden column that addresses one row (PostgreSQL's `ctid`, SQLite's `rowid`), read with
    /// the rows of a table without a primary key so that one of two identical rows can
    /// be edited. `None` when the engine has none or it is not unique in the relation,
    /// as in a partitioned table.
    pub row_locator: Option<String>,
}

impl TableDetails {
    pub fn primary_key(&self) -> Option<&KeyInfo> {
        self.keys.iter().find(|k| k.primary)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    /// The labels of an enum type, in their declared order; empty for other types.
    pub enum_labels: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub name: String,
    pub columns: Vec<String>,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_schema: String,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
}

/// A foreign key as the table it points to sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferencingKey {
    /// The table that has the key.
    pub schema: String,
    pub table: String,
    pub key: ForeignKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexInfo {
    pub name: String,
    pub unique: bool,
}

/// What it takes to recreate an index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexDefinition {
    pub schema: String,
    pub name: String,
    /// The indexed table, in the index's schema.
    pub table: String,
    pub unique: bool,
    /// The access method, such as `btree`.
    pub method: String,
    /// The server's text after the access method: the column list and any clause that
    /// follows it (`include`, `with`, `where`).
    pub elements: String,
    pub comment: Option<String>,
    /// `None` for the database's default tablespace.
    pub tablespace: Option<String>,
    /// The table's `cluster` command orders it by this index.
    pub clustered: bool,
    /// The index identifies rows for logical replication.
    pub replica_identity: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewDefinition {
    pub schema: String,
    pub name: String,
    pub materialized: bool,
    /// The view's query, as the server prints it.
    pub source: String,
    pub comment: Option<String>,
    /// `name=value` settings such as `security_invoker=true`; replacing a view drops
    /// the ones the new statement does not repeat.
    pub options: Vec<String>,
    /// Schema and name of each table, view or materialized view the query reads,
    /// without the view itself.
    pub reads: Vec<(String, String)>,
}

/// The character set and collation a schema's tables get when they name none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaDefaults {
    pub character_set: String,
    pub collation: String,
}

/// What it takes to create a table again. Expressions, types and definitions are SQL
/// as the server prints it; names are unquoted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDefinition {
    /// An ordinary table, which includes a partition that is not partitioned itself.
    pub ordinary: bool,
    /// Set on a partitioned table: what follows `partition by`, such as `RANGE (at)`.
    pub partition_key: Option<String>,
    /// Set on a partition. Its columns, constraints and indexes are then only what it
    /// adds to the parent's; a column has just the default, `not null` and comment of
    /// its own.
    pub partition_of: Option<PartitionOf>,
    /// Schema and name of each partition of a partitioned table, by name.
    pub partitions: Vec<(String, String)>,
    pub comment: Option<String>,
    pub columns: Vec<ColumnDefinition>,
    /// Keys before checks before foreign keys.
    pub constraints: Vec<ConstraintDefinition>,
    /// Indexes that no constraint creates by itself.
    pub indexes: Vec<IndexDefinition>,
}

/// The partitioned table a partition belongs to, and which of its rows it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionOf {
    pub schema: String,
    pub table: String,
    /// As the server prints it, such as `FOR VALUES IN (1)` or `DEFAULT`.
    pub bound: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnDefinition {
    pub name: String,
    pub type_name: String,
    /// Set when it differs from the type's own collation.
    pub collation: Option<String>,
    pub not_null: bool,
    pub default: ColumnDefault,
    /// How an identity column numbers its rows. `None` for a serial one, and where the
    /// engine has no such options.
    pub identity: Option<IdentityOptions>,
    pub comment: Option<String>,
    /// The condition of a check that is part of the column, as SQL. Only MariaDB has
    /// them: redefining the column without it drops it. Elsewhere every check is one of
    /// the table's constraints.
    pub check: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityOptions {
    pub start: i128,
    pub step: i128,
    /// The least and the greatest value, where the engine has them.
    pub bounds: Option<(i128, i128)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ColumnDefault {
    #[default]
    None,
    Expression(String),
    Generated {
        expression: String,
        stored: bool,
    },
    /// Identity columns, and serial ones: their sequence is not part of the table.
    Identity {
        always: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstraintDefinition {
    pub name: String,
    /// The constraint without its name, such as `PRIMARY KEY (id)`.
    pub definition: String,
    /// Schema and table a foreign key points to.
    pub references: Option<(String, String)>,
}

/// A domain, composite or enum type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeDefinition {
    pub name: String,
    pub kind: TypeKind,
    /// Types of the same schema this one is built from.
    pub depends_on: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeKind {
    Domain {
        base_type: String,
        collation: Option<String>,
        default: Option<String>,
        not_null: bool,
        /// Name and definition (`CHECK (...)`) of each check.
        checks: Vec<(String, String)>,
    },
    Composite {
        attributes: Vec<TypeAttribute>,
    },
    Enum {
        labels: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeAttribute {
    pub name: String,
    pub type_name: String,
    pub collation: Option<String>,
}

/// A sequence, without its current value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceDefinition {
    pub schema: String,
    pub name: String,
    /// The type of its values, such as `bigint`.
    pub data_type: String,
    pub start: i64,
    pub increment: i64,
    pub min_value: i64,
    pub max_value: i64,
    pub cache: i64,
    pub cycle: bool,
    pub comment: Option<String>,
    /// Table, in the sequence's schema, and column it is dropped with.
    pub owned_by: Option<(String, String)>,
}
