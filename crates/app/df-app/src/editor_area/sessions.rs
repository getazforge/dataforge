//! The list of open sessions: what each one serves here, and closing it.

use df_core::TxState;
use gpui_kit::*;

use super::EditorArea;
use super::closing::After;
use crate::backend::{Backend, OpenSession, Opener};
use crate::sessions::{SessionsPanel, Use};

impl EditorArea {
    /// Lists the open sessions in the output dock.
    pub fn show_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.output.read(cx).sessions().cloned();
        let sessions = open.unwrap_or_else(|| {
            let (sources, editors) = (self.sources.clone(), cx.entity());
            cx.new(|cx| SessionsPanel::new(sources, &editors, &self.output, window, cx))
        });
        self.output
            .update(cx, |output, cx| output.show_sessions(sessions.clone(), cx));
        self.show_output_dock(window, cx);
        sessions.focus_handle(cx).focus(window, cx);
    }

    /// What a session of `source` serves.
    pub fn use_of(&self, source: &Backend, opener: Opener, cx: &App) -> Use {
        let running = || (TxState::Idle, "Running".into());
        let (name, state) = match opener {
            Opener::Console(number) => match self.consoles.get(&number) {
                Some(console) => {
                    let panel = console.panel.read(cx);
                    let transaction = panel.tx_text().map(|text| (panel.tx_state(), text));
                    let state = transaction.or_else(|| panel.is_running().then(running));
                    (panel.name(), state)
                }
                // Its tab has just been closed.
                None => (format!("Console {number}").into(), None),
            },
            Opener::Table => {
                let open = self.output.read(cx).table_opened(cx);
                let open = open.filter(|open| open.source == *source);
                let name = open.map_or("Table".into(), |open| open.to_string().into());
                (name, None)
            }
            Opener::Transfer { writes: true } => {
                let transaction = (TxState::InTransaction, "In transaction".into());
                ("Transfer".into(), Some(transaction))
            }
            Opener::Transfer { writes: false } => ("Transfer".into(), Some(running())),
            Opener::Explorer => ("Explorer".into(), None),
            Opener::Actions => ("Explorer actions".into(), None),
            Opener::Definitions => ("Definitions".into(), None),
            Opener::Search => ("Search".into(), None),
            Opener::Keys => ("Keys".into(), None),
            Opener::Value => ("Cell value".into(), None),
        };
        Use { name, state }
    }

    /// Ends the session, asking first when something open on it would be lost.
    pub fn close_session(
        &mut self,
        source: &Backend,
        session: &OpenSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lost = match session.owner {
            Opener::Console(number) => {
                return self.end_session(number, After::Disconnect, window, cx);
            }
            Opener::Table => self.pending_on(source.key(), cx),
            Opener::Transfer { .. } => {
                let name = source.source_name();
                Some(format!("A transfer is running on {name}"))
            }
            _ => None,
        };
        let (source, session) = (source.clone(), session.clone());
        let output = self.output.downgrade();
        let close = move |cx: &mut App| {
            source.close_session(&session);
            // The dock is gone only while the window closes.
            let _ = output.update(cx, |output, cx| {
                output.session_closed(source.key(), session.owner, cx)
            });
        };
        match lost {
            Some(lost) => self.ask_to_end("Close session", lost, "Close", close, window, cx),
            None => close(cx),
        }
    }
}
