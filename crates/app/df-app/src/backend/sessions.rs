//! The sessions a source has open: what each is for, and ending one.

use df_core::{SessionId, SessionInfo};

use super::{Backend, BrowseCommand, Command, Core};

/// What a session was opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opener {
    Console(u64),
    /// Browsing the tree, and completion.
    Explorer,
    /// The statements the explorer and the designer run.
    Actions,
    /// Scripts and definitions read from the catalog.
    Definitions,
    /// Usages and texts.
    Search,
    Keys,
    /// The table of the output dock.
    Table,
    /// A long value read in parts.
    Value,
    /// An import, export, copy or compare; one that `writes` does it in a transaction.
    Transfer {
        writes: bool,
    },
}

pub type OpenSession = SessionInfo<Opener>;

impl Backend {
    /// The oldest first.
    pub fn open_sessions(&self) -> Vec<OpenSession> {
        self.sessions.list()
    }

    /// Ends a session that is no console's, whatever it reads; the next request that needs
    /// it opens another.
    pub fn close_session(&self, session: &OpenSession) {
        let close = BrowseCommand::CloseSession(session.id, session.owner);
        self.send(Command::Browse(close));
    }
}

impl Core {
    pub(super) async fn close_session(&self, id: SessionId, opener: Opener) {
        // What an action runs can be in a transaction, so it ends by itself first.
        if opener == Opener::Actions {
            return self.forget(opener).await;
        }
        // Together: forgetting only after the close would let a request in between take
        // the closed session. The close goes first, to interrupt what holds the slot.
        tokio::join!(self.sessions.close(id), self.forget(opener));
    }

    /// Lets go of the session kept for `opener`, once nothing uses it. The grid keeps its
    /// own: opening a table always starts another.
    async fn forget(&self, opener: Opener) {
        match opener {
            Opener::Explorer => *self.explorer.lock().await = None,
            Opener::Actions => *self.action_tab.lock().await = None,
            Opener::Definitions => *self.ddl_session.lock().await = None,
            Opener::Search => *self.search_session.lock().await = None,
            Opener::Keys => *self.keys.lock().await = None,
            Opener::Value => *self.value.lock().await = None,
            Opener::Console(_) | Opener::Table | Opener::Transfer { .. } => {}
        }
    }

    pub(super) async fn drop_sessions(&self) {
        for opener in [
            Opener::Explorer,
            Opener::Actions,
            Opener::Definitions,
            Opener::Search,
            Opener::Keys,
            Opener::Value,
        ] {
            self.forget(opener).await;
        }
    }
}
