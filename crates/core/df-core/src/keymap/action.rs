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
}

impl Action {
    pub const ALL: [Self; 9] = [
        Self::Execute,
        Self::Refresh,
        Self::OpenData,
        Self::EditTable,
        Self::ReformatCode,
        Self::FindObject,
        Self::New,
        Self::FindUsages,
        Self::FindAction,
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
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}
