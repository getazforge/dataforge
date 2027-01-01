//! What a table's draft is made of.

use df_sql::ddl::{Identity, ReferentialAction};

/// Tells a column apart from the others whatever it is called.
pub type ColumnId = u32;

/// The kinds of thing a table is made of, each with a list of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Column,
    /// The primary key and the unique constraints.
    Key,
    ForeignKey,
    Index,
    Check,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftColumn {
    pub id: ColumnId,
    pub name: String,
    /// SQL, with any clause the user writes after the type.
    pub data_type: String,
    pub not_null: bool,
    /// An SQL expression; empty for none.
    pub default: String,
    /// The default is the server's way of generating the value, which stays as it is.
    pub fixed_default: bool,
    /// Set for an identity column, whose numbering is blank where the engine has no
    /// options: `auto_increment` and `autoincrement`. See [`TableDraft::set_identity`](super::TableDraft::set_identity).
    pub identity: Option<Identity>,
    pub comment: String,
}

/// What the server knows a key, a check or an index of its own by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnServer {
    pub name: String,
    /// Set when it says more than the draft can hold, to what the server prints: it can
    /// be removed, but not edited.
    pub locked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftKey {
    /// A table has one primary key at most: see [`TableDraft::set_primary_key`].
    pub primary: bool,
    /// Empty for one the server makes up.
    pub name: String,
    /// In key order.
    pub columns: Vec<ColumnId>,
    /// `None` for one that is not on the server.
    pub server: Option<OnServer>,
}

/// A column of a foreign key and the one it points at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftPair {
    /// `None` until one of the table's is chosen.
    pub column: Option<ColumnId>,
    pub target: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftForeignKey {
    /// Empty for one the server makes up.
    pub name: String,
    pub ref_schema: String,
    pub ref_table: String,
    pub pairs: Vec<DraftPair>,
    /// `None` for what the engine does by itself.
    pub on_delete: Option<ReferentialAction>,
    pub on_update: Option<ReferentialAction>,
    pub server: Option<OnServer>,
}

impl DraftForeignKey {
    /// The table's own columns, those chosen so far.
    pub fn columns(&self) -> Vec<ColumnId> {
        self.pairs.iter().filter_map(|pair| pair.column).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftIndex {
    /// Empty for one made of the table's and the columns' names.
    pub name: String,
    pub columns: Vec<ColumnId>,
    pub unique: bool,
    pub server: Option<OnServer>,
    /// The columns a locked one uses, in its expressions and clauses too.
    pub(super) uses: Vec<ColumnId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftCheck {
    /// A boolean SQL expression.
    pub expression: String,
    pub server: Option<OnServer>,
}
