//! What a source's core is asked for.

use std::path::PathBuf;

use df_core::compare::data::DataDiff;
use df_core::diagram::Described;
use df_core::dump::{RestoreOptions, Script, ToolRun};
use df_core::grid::Dml;
use df_core::grid::full_text::{TextFound, TextQuery};
use df_core::grid::related::Relation;
use df_core::import::{ImportReport, Sample};
use df_core::usages::Usages;
use df_core::value_panel::Part;
use df_core::{
    Comparison, Confirmation, CoreError, Diagram, Format, ObjectPath, ScriptConfirmation, SessionId,
};
use df_driver_api::{
    Engine, HashFieldEdit, KeyPage, KeyValue, RowSet, SchemaObjects, TableDefinition, TableDetails,
};
use tokio::sync::oneshot;

use super::completion::CompletionRequest;
use super::{
    ActiveSource, CellEdit, Changed, CompareRequest, CopyRequest, DdlRequest, DocumentRequest,
    Documentation, Edited, Export, ExportText, Import, KeyAt, KeySearch, Lent, ListedSchemas,
    Opener, Page, PasteRow, Pasted, QueryCommand, Staging, StructureRequest, SubmitFrom, Submitted,
    TableRows, ToolJob, ToolRequest, ValueAt,
};

pub(super) type Reply<T> = oneshot::Sender<Result<T, CoreError>>;

pub enum Command {
    Browse(BrowseCommand),
    Query(QueryCommand),
    /// Opens the next sessions as the source is saved now.
    Take(Box<ActiveSource>),
    /// Ends every session, whatever runs on it; the next request opens others.
    EndSessions,
}

/// What the explorer and the table grid ask for.
pub enum BrowseCommand {
    Schemas(Reply<Vec<String>>),
    Complete(CompletionRequest),
    Schema(String, Reply<SchemaObjects>),
    /// Reads a table's columns, keys and indexes; kept until its schema is listed again.
    TableDetails(String, String, Reply<TableDetails>),
    /// Reads the names of the types a PostgreSQL schema declares.
    Types(String, Reply<Vec<String>>),
    /// Reads every table and view of a schema, until its end or the answer is dropped.
    Diagram(String, Reply<Diagram>),
    /// Reads one table of a diagram again.
    DiagramTable(String, String, Reply<Described>),
    OpenTable(String, String, Reply<Page>),
    /// Reads which tables point to this one.
    Referencing(String, String, Reply<Vec<Relation>>),
    /// Opens the table again with pages of this many rows.
    ResizePages(usize, TableRows, Reply<Page>),
    /// Moves the open table's window to a 1-based row.
    GotoRow(u64, Reply<Page>),
    /// Applies a WHERE and ORDER BY to the open table.
    ApplyFilter(String, String, Reply<Page>),
    EditCell(CellEdit, Reply<Edited>),
    Submit(SubmitFrom, Reply<Submitted>),
    Revert(Reply<()>),
    /// Changes what is pending: a new or deleted row, or one change reverted.
    Stage(Staging, Reply<Changed>),
    Paste(Vec<PasteRow>, Reply<Pasted>),
    Preview(Reply<Vec<Dml>>),
    CountRows(Reply<u64>),
    Export(Export, Reply<u64>),
    ExportText(ExportText, Reply<(String, u64)>),
    /// Reads the first rows an export writes.
    SampleTable(TableRows, Reply<RowSet>),
    Import(Import, Reply<ImportReport>),
    /// Reads the first rows of a file; the flag says whether its first line is a header.
    SampleFile(PathBuf, Format, bool, Reply<Sample>),
    LendSession(Reply<Lent>),
    Copy(CopyRequest, Reply<u64>),
    Compare(CompareRequest, Reply<DataDiff>),
    CompareStructure(StructureRequest, Reply<Comparison>),
    /// Runs the tool until it ends or the answer is dropped.
    RunTool(ToolRequest, Reply<ToolRun>),
    /// The command line of a dump or a restore, or why it is refused.
    ToolCommand(ToolJob, Reply<String>),
    /// Reads the script of a restore, if it has one, until its end or the answer is dropped.
    ReadScript(RestoreOptions, Reply<Option<Script>>),
    /// Cancels the count on the server.
    StopCount,
    /// Runs the statement the user confirmed.
    RunAction(Confirmation, Reply<()>),
    /// Runs a confirmed script, such as a new table's, on the same session.
    RunScript(ScriptConfirmation, Reply<()>),
    /// Cancels either on the server.
    StopAction,
    /// Reads a DDL script, in the syntax of the engine.
    GenerateDdl(Engine, DdlRequest, Reply<String>),
    /// Reads what the server has of one table.
    TableDefinition(String, String, Reply<TableDefinition>),
    Document(DocumentRequest, Reply<Documentation>),
    /// Reads what uses an object, among the schemas given.
    Usages(ObjectPath, ListedSchemas, Reply<Usages>),
    /// Looks for a text in the rows of a table.
    SearchText(TextQuery, String, String, Reply<Option<TextFound>>),
    /// Cancels either on the server.
    StopSearch,
    /// Reads the first part of a value, or the next one of the open value. Dropping the
    /// answer cancels it.
    ReadValue(Option<ValueAt>, Reply<Part>),
    /// Drops the sessions a lost connection left behind; the next request opens others.
    Reconnect,
    CloseSession(SessionId, Opener),
    Keys(KeySearch, Reply<KeyPage>),
    OpenKey(KeyAt, Reply<KeyValue>),
    /// Saves a hash field and reads the hash again.
    EditField(KeyAt, HashFieldEdit, Reply<KeyValue>),
}
