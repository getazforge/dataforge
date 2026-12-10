/// The question asked when a tab with an open transaction is closed. DataGrip closes
/// such a tab silently and leaves the server session idle in transaction (EDT-009).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosePrompt {
    pub connection: String,
    pub options: [CloseAnswer; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAnswer {
    Commit,
    Rollback,
    /// Keep the tab open.
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    Closed,
    /// Nothing was closed: the user has to answer first.
    NeedsAnswer(ClosePrompt),
    /// The user chose Cancel; the tab and its transaction stay open.
    StayedOpen,
}
