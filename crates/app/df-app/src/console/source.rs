//! The data source a console is on: everything it runs goes there, and its tab says so.
//! Another one is chosen in the toolbar.

use std::rc::Rc;

use df_core::schema::{dialect_of, engine_of};
use df_core::{Isolation, TxMode, TxState, isolation_levels};
use df_driver_api::Engine;
use df_sql::Dialect;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::EditorState;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::*;

use super::completions::ConsoleCompletions;
use super::{ConsolePanel, unknown_tables};
use crate::backend::{Backend, TxRequest};
use crate::engine_icon::engine_icon;
use crate::explorer::ExplorerPanel;
use crate::highlighter::highlight;
use crate::popup::marked_item;

/// Another data source was chosen for the console, which stays on its own until told.
pub struct SourceChosen(pub Backend);

impl EventEmitter<SourceChosen> for ConsolePanel {}

/// Gives the editor the language and the completion of `engine`, and the names of
/// `backend`.
pub(super) fn set_language(
    editor: &Entity<EditorState>,
    backend: &Backend,
    console: u64,
    engine: Engine,
    explorer: &Entity<ExplorerPanel>,
    cx: &mut App,
) {
    let dialect = dialect_of(engine).ok();
    let completes = dialect.is_some() || engine == Engine::MongoDb;
    editor.update(cx, |state, cx| {
        highlight(state, dialect, cx);
        let lsp = state.lsp_mut();
        lsp.completion_provider = completes.then(|| {
            Rc::new(ConsoleCompletions::new(
                backend,
                console,
                dialect,
                explorer.downgrade(),
            )) as Rc<_>
        });
        // A join with its `on` condition is longer than a name.
        lsp.completion_menu.max_width = px(640.);
    });
}

impl ConsolePanel {
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// The engine its text is for: the source's, or while there is none the one of the
    /// dialect chosen.
    pub(super) fn engine(&self) -> Engine {
        match self.chosen_dialect() {
            Some(chosen) => engine_of(chosen),
            None => self.backend.engine(),
        }
    }

    /// The SQL its text is in; `None` for what is not SQL.
    pub fn dialect(&self) -> Option<Dialect> {
        dialect_of(self.engine()).ok()
    }

    /// The dialect the user chose, which a data source overrules.
    pub fn chosen_dialect(&self) -> Option<Dialect> {
        self.chosen.filter(|_| self.is_unbound())
    }

    /// Whether there is no data source to say which dialect its text is in.
    pub fn is_unbound(&self) -> bool {
        self.backend.source().is_err()
    }

    pub fn choose_dialect(&mut self, dialect: Dialect, cx: &mut Context<Self>) {
        self.chosen = Some(dialect);
        self.speak(cx);
        cx.notify();
    }

    fn speak(&self, cx: &mut App) {
        for view in self.views() {
            set_language(
                view,
                &self.backend,
                self.number,
                self.engine(),
                &self.explorer,
                cx,
            );
        }
    }

    pub(super) fn watch_tables(&mut self, cx: &mut Context<Self>) {
        let watched = self
            .views()
            .filter_map(|view| unknown_tables::watch(view, &self.explorer, &self.backend, cx))
            .collect();
        self._unknown_tables = watched;
    }

    /// Goes on with another source. The session on the one before ends, and rolls back
    /// what is open on it.
    pub fn set_backend(&mut self, backend: Backend, cx: &mut Context<Self>) {
        self.end();
        self.disconnected = false;
        self.backend = backend;
        self.chosen = None;
        self.speak(cx);
        for view in self.views() {
            view.update(cx, |view, cx| {
                // They were about names of the source before.
                if let Some(marks) = view.diagnostics_mut() {
                    marks.clear();
                }
                cx.notify();
            });
        }
        self.watch_tables(cx);
        self.output
            .update(cx, |output, cx| output.follow_source(&self.backend, cx));
        if !self.takes_sql() {
            self.mode = TxMode::Auto;
        }
        if !isolation_levels(self.engine()).contains(&self.isolation) {
            self.isolation = Isolation::default();
        }
        self.session_ended(cx);
    }

    /// Ends the console's session, cancelling what it runs.
    pub fn end(&self) {
        self.backend.close(self.number);
    }

    /// Ends the session and says so until the next run opens another.
    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.end();
        self.disconnected = true;
        self.session_ended(cx);
    }

    pub fn stop(&self) {
        self.backend.stop(self.number);
    }

    /// The next run opens another session, in the same mode and isolation level. Answers
    /// whether a transaction was open on the one that ended.
    pub fn session_ended(&mut self, cx: &mut Context<Self>) -> bool {
        self.session += 1;
        // The explorer lists the source anew when it connects again.
        self.changes.clear();
        let was_open = self.tx_state.is_open();
        self.set_tx_state(TxState::Idle);
        if self.backend.source().is_ok() {
            // They reach the core before the next run does.
            if self.mode == TxMode::Manual {
                self.request_transaction(TxRequest::SetMode(TxMode::Manual), cx)
                    .detach();
            }
            if self.isolation != Isolation::default() {
                self.request_transaction(TxRequest::SetIsolation(self.isolation), cx)
                    .detach();
            }
        }
        cx.notify();
        was_open
    }

    /// The source, to be changed for another.
    pub(super) fn source_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.backend.clone();
        let (this, explorer) = (cx.weak_entity(), self.explorer.clone());
        let button = Button::new("console-source")
            .label(current.source_name())
            .tooltip("Data source")
            .ghost()
            .small()
            .dropdown_caret(true);
        let button = match current.source() {
            Ok(source) => button.icon(engine_icon(source.engine, cx)),
            Err(_) => button,
        };
        button.dropdown_menu(move |menu, _, cx| {
            let sources: Vec<_> = explorer.read(cx).sources().cloned().collect();
            sources.into_iter().fold(menu, |menu, source| {
                let (this, engine) = (this.clone(), source.engine());
                let item = marked_item(source.source_name(), move |cx| engine_icon(engine, cx));
                menu.item(
                    item.checked(source == current)
                        .on_click(move |_, window, cx| {
                            let (this, source) = (this.clone(), source.clone());
                            // After the menu has closed and given the focus back.
                            window.defer(cx, move |window, cx| {
                                // A console closed meanwhile has no source to change.
                                let _ = this.update(cx, |this, cx| {
                                    this.editor.focus_handle(cx).focus(window, cx);
                                    cx.emit(SourceChosen(source));
                                });
                            });
                        }),
                )
            })
        })
    }
}
