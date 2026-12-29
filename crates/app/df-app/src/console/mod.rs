mod background;
#[cfg(test)]
mod background_tests;
mod commands;
mod completions;
#[cfg(test)]
mod completions_tests;
mod context_menu;
#[cfg(test)]
mod context_menu_tests;
mod error_mark;
#[cfg(test)]
mod error_mark_tests;
mod find;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod guard_tests;
mod line_edits;
#[cfg(test)]
mod line_edits_tests;
#[cfg(test)]
mod mongodb_tests;
#[cfg(test)]
mod redis_tests;
mod reformat;
#[cfg(test)]
mod reformat_tests;
mod schema_changes;
#[cfg(test)]
mod tests;
mod toolbar;
mod transaction;
mod unknown_tables;
#[cfg(test)]
mod unknown_tables_tests;

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelInfo, PanelState};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::{Icon, Sizable, v_flex};
use gpui_kit::*;

use df_core::workspace::{HistoryEntry, QueryHistory};
use df_core::{TxMode, TxState, query};
use df_driver_api::Engine;
use df_sql::affected::Affected;

use crate::backend::{Backend, RunReport};
use crate::editor_area::{TabTitle, tab_list};
use crate::engine_icon::engine_icon;
use crate::explorer::ExplorerPanel;
use crate::output::ConsoleOutput;
use crate::production;
use crate::query_history::{self, HistoryDialog, ShowQueryHistory};
use crate::source_label;
pub use commands::{Available, ConsoleCommand, ShowObject};
use completions::SqlCompletions;
pub use find::{Find, Replace};
pub use line_edits::{DuplicateLine, JoinLines, ToggleCase, ToggleLineComment};
pub(crate) use toolbar::divider;
pub use transaction::tx_badge;

/// The name the console goes by in a captured layout. Its number, saved next to it,
/// tells the consoles apart.
pub const PANEL_NAME: &str = "ConsolePanel";

/// The close button of the console's tab was clicked.
pub struct CloseRequested;

/// The console has something new in its output to put on screen.
pub struct ShowOutput;

/// The console's tab is wanted on screen, with its output.
pub struct Reveal;

/// The console's tab came on screen.
pub struct Displayed;

/// What a console opened for a script starts with.
pub struct Script {
    /// `None` names the console after its number.
    pub title: Option<SharedString>,
    pub text: String,
}

/// The console: a highlighted editor with completion for SQL, a plain one for Redis and
/// MongoDB.
/// Run sends the statement under the caret, or the selection, to the console's own
/// session, and Run script the whole text; both fill the console's output. Stop cancels
/// its run on the server. In manual mode, Commit and Roll back end the transaction.
pub struct ConsolePanel {
    /// Its tab is the one its group shows.
    shown: bool,
    number: u64,
    /// `None` for a console named after its number.
    title: Option<SharedString>,
    /// The name of the data source the tab is bound to, as it is saved. Runs go to the
    /// active source, whatever it says.
    data_source: String,
    editor: Entity<EditorState>,
    backend: Backend,
    output: Entity<ConsoleOutput>,
    /// As the output last said.
    running: bool,
    /// As the console's session last reported them.
    mode: TxMode,
    tx_state: TxState,
    /// What its DDL changed and the explorer has not been told.
    changes: Vec<Affected>,
    /// The app's one history.
    history: Entity<QueryHistory>,
    /// The last history popup opened from this console.
    history_dialog: Option<HistoryDialog>,
    /// How many runs were sent, so only the last one marks its failure.
    runs: u64,
    /// The Find and Replace bar, while it is open.
    find: Option<find::FindBar>,
    /// What the names in the text can stand for.
    explorer: Entity<ExplorerPanel>,
    /// Keeps the unknown tables marked; `None` where none are judged.
    _unknown_tables: Option<[Subscription; 2]>,
}

fn is_sql(engine: Engine) -> bool {
    !matches!(engine, Engine::Redis | Engine::MongoDb)
}

impl ConsolePanel {
    /// Without a `script`, the console starts empty.
    pub fn new(
        number: u64,
        script: Option<Script>,
        backend: Backend,
        history: Entity<QueryHistory>,
        explorer: Entity<ExplorerPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title, text) = match script {
            Some(script) => (script.title, script.text),
            None => (None, String::new()),
        };
        let sql = is_sql(backend.engine());
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(if sql { "sql" } else { "text" })
                // The console has its own Find bar.
                .searchable(false)
                .line_number(true)
                .default_value(text)
        });
        if sql {
            editor.update(cx, |state, _| {
                let lsp = state.lsp_mut();
                lsp.completion_provider = Some(Rc::new(SqlCompletions::new(&backend)));
                // A join with its `on` condition is longer than a name.
                lsp.completion_menu.max_width = px(640.);
            });
        }
        let output = cx.new(|cx| ConsoleOutput::new(backend.clone(), window, cx));
        cx.observe(&output, |this, output, cx| {
            let running = output.read(cx).is_running();
            if std::mem::replace(&mut this.running, running) != running {
                cx.notify();
            }
        })
        .detach();
        reformat::bind_keys(cx);
        line_edits::bind_keys(cx);
        find::bind_keys(cx);
        commands::bind_keys(cx);
        let data_source = backend.source_name();
        let unknown_tables = unknown_tables::watch(&editor, &explorer, &backend, cx);
        Self {
            shown: false,
            number,
            title,
            data_source,
            editor,
            backend,
            output,
            running: false,
            mode: TxMode::Auto,
            tx_state: TxState::Idle,
            changes: Vec::new(),
            history,
            history_dialog: None,
            runs: 0,
            find: None,
            explorer,
            _unknown_tables: unknown_tables,
        }
    }

    pub fn name(&self) -> SharedString {
        self.title
            .clone()
            .unwrap_or_else(|| format!("Console {}", self.number).into())
    }

    /// Names the tab, or gives it back the name after its number.
    pub fn set_title(&mut self, title: Option<SharedString>, cx: &mut Context<Self>) {
        self.title = title;
        cx.notify();
    }

    pub fn data_source(&self) -> &str {
        &self.data_source
    }

    pub fn bind(&mut self, data_source: String) {
        self.data_source = data_source;
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Whether it takes SQL. Redis commands and MongoDB expressions have no plan, SQL
    /// comments or layout, and no transaction the console could end.
    fn takes_sql(&self) -> bool {
        is_sql(self.backend.engine())
    }

    pub fn output(&self) -> &Entity<ConsoleOutput> {
        &self.output
    }

    /// What Run does: the console takes the focus and runs the statement under the
    /// caret, or the selection.
    pub fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Buttons take no focus, and the console that runs is the one the status bar
        // and a new tab should follow.
        self.editor.focus_handle(cx).focus(window, cx);
        self.run_at_caret(window, cx);
    }

    fn run_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((offset, sql)) = self.statement_at_caret(cx) {
            self.run(sql, offset, window, cx);
        }
    }

    /// The selection, or else the statement under the caret, and the byte of the text
    /// where it starts.
    fn statement_at_caret(&self, cx: &App) -> Option<(usize, String)> {
        let editor = self.editor.read(cx);
        let selection = editor.selected_range();
        if selection.is_empty() {
            let script = editor.value();
            query::statement_at(self.backend.engine(), &script, editor.cursor())
                .map(|statement| (statement.span.start, statement.text.to_owned()))
        } else {
            Some((selection.start, editor.selected_value().to_string()))
        }
    }

    fn run_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let script = self.editor.read(cx).value();
        if !script.trim().is_empty() {
            self.run(script.to_string(), 0, window, cx);
        }
    }

    /// Runs `sql`, which starts at byte `offset` of the editor's text; one that
    /// [`production::question`] asks about, once the user agreed.
    fn run(&mut self, sql: String, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Where the run goes, whatever the tab is bound to.
        let source = self.backend.source_name();
        let Some(question) = production::question(&source, self.backend.engine(), &sql, cx) else {
            return self.send(sql, offset, window, cx);
        };
        let console = cx.weak_entity();
        let run = move |window: &mut Window, cx: &mut App| {
            // A console closed meanwhile runs nothing.
            let _ = console.update(cx, |console, cx| {
                console.send(sql.clone(), offset, window, cx)
            });
        };
        production::ask(question, run, window, cx);
    }

    fn send(&mut self, sql: String, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let answer = self.backend.run(self.number, &sql);
        let answer = self.listing(&sql, answer, cx);
        let answer = self.learning_tx_state(answer, |report| report.tx_state, cx);
        let answer = self.noting_changes(answer, cx);
        let answer = self.recording(answer, cx);
        let answer = self.marking(&sql, offset, answer, cx);
        let answer = self.announcing(answer, window, cx);
        self.output
            .update(cx, |output, cx| output.await_run(sql, answer, cx));
        cx.emit(ShowOutput);
    }

    /// `answer`, once the history has each statement it has a result for.
    fn recording(
        &self,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<RunReport, String>> + 'static {
        let history = self.history.downgrade();
        // The source the run was sent to, whatever the tab is bound to by the end.
        let data_source = self.data_source().to_owned();
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            if let Ok(report) = &answer {
                // The history outlives every console, and goes only with the window.
                let _ = history.update(&mut cx, |history, cx| {
                    for result in &report.run.statements {
                        history.push(HistoryEntry::new(&data_source, result));
                    }
                    cx.notify();
                });
            }
            answer
        }
    }

    fn show_history(&mut self, _: &ShowQueryHistory, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = query_history::open(
            self.history.clone(),
            self.data_source.clone(),
            self.editor.clone(),
            window,
            cx,
        );
        self.history_dialog = Some(dialog);
    }

    #[cfg(test)]
    pub fn history_dialog(&self) -> Option<&HistoryDialog> {
        self.history_dialog.as_ref()
    }

    fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.focus_handle(cx).focus(window, cx);
        // A selection may hold nothing but blanks and comments.
        let statement = self.statement_at_caret(cx).map(|(_, sql)| sql);
        let Some(sql) =
            statement.filter(|sql| !query::split(self.backend.engine(), sql).is_empty())
        else {
            return;
        };
        let answer = self.backend.explain(self.number, &sql);
        let answer = self.listing(&sql, answer, cx);
        let answer = self.learning_tx_state(answer, |report| report.tx_state, cx);
        self.output
            .update(cx, |output, cx| output.await_plan(sql, answer, window, cx));
        cx.emit(ShowOutput);
    }
}

impl EventEmitter<PanelEvent> for ConsolePanel {}

impl EventEmitter<CloseRequested> for ConsolePanel {}

impl EventEmitter<ShowOutput> for ConsolePanel {}

impl EventEmitter<Reveal> for ConsolePanel {}

impl EventEmitter<Displayed> for ConsolePanel {}

impl EventEmitter<ShowObject> for ConsolePanel {}

/// Focusing a console, as clicking its tab does, puts the caret in its editor.
impl Focusable for ConsolePanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl BasePanel for ConsolePanel {
    fn panel_name(&self) -> &'static str {
        PANEL_NAME
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.shown = active;
        if active {
            cx.emit(Displayed);
        }
        cx.notify();
    }

    fn dump(&self, _: &App) -> PanelState {
        let mut state = PanelState::new(PANEL_NAME);
        state.info = PanelInfo::panel(self.number.into());
        state
    }
}

impl Panel for ConsolePanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = match self.backend.source() {
            Ok(source) if source.name == self.data_source => {
                engine_icon(source.engine, cx).into_any_element()
            }
            _ => Icon::new(IconName::SquareTerminal)
                .small()
                .into_any_element(),
        };
        let source = self.data_source.clone();
        let title = TabTitle {
            icon,
            name: self.name(),
            source: (!source.is_empty()).then(|| source.into()),
            shown: self.shown,
            tint: source_label::color_of(&self.data_source, cx),
        };
        let close_id = ("close-console", self.number).into();
        title.render(close_id, |cx| cx.emit(CloseRequested), cx)
    }

    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        tab_list(cx)
    }
}

impl Render for ConsolePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let editor = div()
            .id("editor")
            .test_support()
            .flex_1()
            .min_h_0()
            .child(
                Editor::new(&self.editor)
                    // Its own menu moves the caret and then shows nothing: ours follows.
                    .context_menu(|_, _, _| NativeMenu::new())
                    .bordered(false)
                    .size_full(),
            )
            .context_menu(move |menu, _, cx| context_menu::build(menu, &this, cx));
        self.on_commands(v_flex(), cx)
            .size_full()
            .key_context(query_history::CONTEXT)
            .on_action(cx.listener(Self::show_history))
            .on_action(cx.listener(Self::reformat))
            .on_action(cx.listener(Self::toggle_line_comment))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::join_lines))
            .on_action(cx.listener(Self::toggle_case))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::replace))
            .on_action(cx.listener(Self::close_find))
            .child(self.toolbar(cx))
            .children(self.find.as_ref().map(|bar| bar.render(cx)))
            .child(editor)
    }
}
