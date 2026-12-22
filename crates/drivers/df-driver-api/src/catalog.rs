//! Database objects as the explorer shows them. Listing a schema returns names only;
//! details load per table when it is expanded (EXP-008).

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaObjects {
    /// Top-level tables; partitions appear under their parent.
    pub tables: Vec<TableEntry>,
    pub views: Vec<String>,
    pub materialized_views: Vec<String>,
    /// Functions and procedures.
    pub routines: Vec<String>,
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
    /// The view's query, as the server prints it.
    pub source: String,
    pub comment: Option<String>,
    /// `name=value` settings such as `security_invoker=true`; replacing a view drops
    /// the ones the new statement does not repeat.
    pub options: Vec<String>,
}
