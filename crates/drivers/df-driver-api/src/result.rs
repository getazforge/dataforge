/// A result column as the server describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The server's type name, such as `numeric` or `timestamptz`.
    pub type_name: String,
}

/// Cell values as display text; `None` is SQL NULL. Typed values arrive with cell
/// editing (DG-GRD-005), when a consumer needs them.
pub type Row = Vec<Option<String>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// The statement produced more rows than were read.
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecOutcome {
    Rows(RowSet),
    /// A statement without a result set, with the number of rows it changed.
    Command {
        rows_affected: u64,
    },
}
