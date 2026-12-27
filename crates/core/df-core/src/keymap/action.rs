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
    Settings,
    Find,
    Replace,
}

impl Action {
    pub const ALL: [Self; 16] = [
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
        Self::Settings,
        Self::Find,
        Self::Replace,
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
            Self::Settings => "settings",
            Self::Find => "find",
            Self::Replace => "replace",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}
