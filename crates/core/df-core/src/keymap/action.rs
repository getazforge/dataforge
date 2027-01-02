/// What a shortcut triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Execute,
    Refresh,
    OpenData,
    EditTable,
    ReformatCode,
    FindObject,
    New,
    FindUsages,
    FindAction,
    ToggleLineComment,
    DuplicateLine,
    JoinLines,
    ToggleCase,
    Complete,
    Settings,
    Find,
    Replace,
    AddRow,
    CloneRow,
    DeleteRows,
    RevertSelected,
    Submit,
    GoToDefinition,
    ManageColumns,
    Quit,
    RecordView,
    QuickDocumentation,
    FullTextSearch,
    MoveToFolder,
    ToggleBookmark,
    GoToRelated,
    GoToRow,
    ValuePanel,
    Explorer,
    Files,
    Output,
}

impl Action {
    pub const ALL: [Self; 36] = [
        Self::Execute,
        Self::Refresh,
        Self::OpenData,
        Self::EditTable,
        Self::ReformatCode,
        Self::FindObject,
        Self::New,
        Self::FindUsages,
        Self::FindAction,
        Self::ToggleLineComment,
        Self::DuplicateLine,
        Self::JoinLines,
        Self::ToggleCase,
        Self::Complete,
        Self::Settings,
        Self::Find,
        Self::Replace,
        Self::AddRow,
        Self::CloneRow,
        Self::DeleteRows,
        Self::RevertSelected,
        Self::Submit,
        Self::GoToDefinition,
        Self::ManageColumns,
        Self::Quit,
        Self::RecordView,
        Self::QuickDocumentation,
        Self::FullTextSearch,
        Self::MoveToFolder,
        Self::ToggleBookmark,
        Self::GoToRelated,
        Self::GoToRow,
        Self::ValuePanel,
        Self::Explorer,
        Self::Files,
        Self::Output,
    ];

    /// The stable name of the action.
    pub fn id(self) -> &'static str {
        match self {
            Self::Execute => "execute",
            Self::Refresh => "refresh",
            Self::OpenData => "open_data",
            Self::EditTable => "edit_table",
            Self::ReformatCode => "reformat_code",
            Self::FindObject => "find_object",
            Self::New => "new",
            Self::FindUsages => "find_usages",
            Self::FindAction => "find_action",
            Self::ToggleLineComment => "toggle_line_comment",
            Self::DuplicateLine => "duplicate_line",
            Self::JoinLines => "join_lines",
            Self::ToggleCase => "toggle_case",
            Self::Complete => "complete",
            Self::Settings => "settings",
            Self::Find => "find",
            Self::Replace => "replace",
            Self::AddRow => "add_row",
            Self::CloneRow => "clone_row",
            Self::DeleteRows => "delete_rows",
            Self::RevertSelected => "revert_selected",
            Self::Submit => "submit",
            Self::GoToDefinition => "go_to_definition",
            Self::ManageColumns => "manage_columns",
            Self::Quit => "quit",
            Self::RecordView => "record_view",
            Self::QuickDocumentation => "quick_documentation",
            Self::FullTextSearch => "full_text_search",
            Self::MoveToFolder => "move_to_folder",
            Self::ToggleBookmark => "toggle_bookmark",
            Self::GoToRelated => "go_to_related",
            Self::GoToRow => "go_to_row",
            Self::ValuePanel => "value_panel",
            Self::Explorer => "explorer",
            Self::Files => "files",
            Self::Output => "output",
        }
    }

    /// Whether the action is one of the table grid's. Its shortcut works only while
    /// the grid has the focus, where it wins over the same chord elsewhere.
    pub fn in_table_grid(self) -> bool {
        matches!(
            self,
            Self::AddRow
                | Self::CloneRow
                | Self::DeleteRows
                | Self::RevertSelected
                | Self::Submit
                | Self::ManageColumns
                | Self::RecordView
                | Self::GoToRelated
                | Self::GoToRow
                | Self::ValuePanel
        )
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}
