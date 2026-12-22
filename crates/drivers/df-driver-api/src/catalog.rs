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
    /// A hidden column that addresses one physical row (PostgreSQL's `ctid`), read with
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

/// What it takes to create a table again. Expressions, types and definitions are SQL
/// as the server prints it; names are unquoted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDefinition {
    /// An ordinary table. Partitioned and foreign tables need clauses not read here.
    pub ordinary: bool,
    pub columns: Vec<ColumnDefinition>,
    /// Keys before checks before foreign keys.
    pub constraints: Vec<ConstraintDefinition>,
    /// Indexes that no constraint creates by itself.
    pub indexes: Vec<IndexDefinition>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnDefinition {
    pub name: String,
    pub type_name: String,
    /// Set when it differs from the type's own collation.
    pub collation: Option<String>,
    pub not_null: bool,
    pub default: ColumnDefault,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexDefinition {
    pub name: String,
    pub unique: bool,
    /// The whole `CREATE INDEX` statement, with a schema-qualified table.
    pub statement: String,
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
