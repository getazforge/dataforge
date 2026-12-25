mod completions;
#[cfg(test)]
mod tests;
mod transaction;

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelInfo, PanelState};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{IconName, Sizable, h_flex, v_flex};
use gpui_kit::*;

use df_core::{TxMode, TxState};

use crate::backend::Backend;
use crate::dev_source;
use crate::output::ConsoleOutput;
use completions::SqlCompletions;
pub use transaction::tx_badge;

/// The name the console goes by in a captured layout. Its number, saved next to it,
/// tells the consoles apart.
pub const PANEL_NAME: &str = "ConsolePanel";

/// The close button of the console's tab was clicked.
pub struct CloseRequested;

/// The console has something new in its output to put on screen.
pub struct ShowOutput;

/// What a console opened for a script starts with.
pub struct Script {
    /// `None` names the console after its number.
    pub title: Option<SharedString>,
    pub text: String,
}

/// SQL console: a highlighted editor with keyword completion. Run sends the statement
/// under the caret, or the selection, to the console's own session, and Run script the
/// whole text; both fill the console's output. Stop cancels its run on the server.
/// In manual mode, Commit and Roll back end the transaction.
pub struct ConsolePanel {
    number: u64,
    /// `None` for a console named after its number.
    title: Option<SharedString>,
    /// The name of the data source the tab is bound to, as it is saved. Runs go to the
    /// development source, the only one there is, whatever it says.
    data_source: String,
    editor: Entity<EditorState>,
    backend: Backend,
    output: Entity<ConsoleOutput>,
    /// As the console's session last reported them.
    mode: TxMode,
    tx_state: TxState,
}

impl ConsolePanel {
    /// Without a `script`, the console starts with the development statements.
    pub fn new(
        number: u64,
        script: Option<Script>,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title, text) = match script {
            Some(script) => (script.title, script.text),
            None => (None, dev_source::SCRIPT.to_owned()),
        };
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .line_number(true)
                .default_value(text)
        });
        editor.update(cx, |state, _| {
            state.lsp_mut().completion_provider = Some(Rc::new(SqlCompletions));
        });
        let output = cx.new(|cx| ConsoleOutput::new(backend.clone(), window, cx));
        Self {
            number,
            title,
            data_source: dev_source::profile().config.name,
            editor,
            backend,
            output,
            mode: TxMode::Auto,
            tx_state: TxState::Idle,
        }
    }

    pub fn name(&self) -> SharedString {
        self.title
            .clone()
            .unwrap_or_else(|| format!("Console {}", self.number).into())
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

    pub fn output(&self) -> &Entity<ConsoleOutput> {
        &self.output
    }

    /// What Run does: the console takes the focus and runs the statement under the
    /// caret, or the selection.
    pub fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Buttons take no focus, and the console that runs is the one the status bar
        // and a new tab should follow.
        self.editor.focus_handle(cx).focus(window, cx);
        self.run_at_caret(cx);
    }

    fn run_at_caret(&mut self, cx: &mut Context<Self>) {
        if let Some(sql) = self.statement_at_caret(cx) {
            self.run(sql, cx);
        }
    }

    /// The selection, or else the statement under the caret.
    fn statement_at_caret(&self, cx: &App) -> Option<String> {
        let editor = self.editor.read(cx);
        let selection = editor.selected_range();
        if selection.is_empty() {
            let script = editor.value();
            df_sql::statement_at(&script, editor.cursor())
                .map(|statement| statement.text.to_owned())
        } else {
            Some(editor.selected_value().to_string())
        }
    }

    fn run_script(&mut self, cx: &mut Context<Self>) {
        let script = self.editor.read(cx).value();
        if !script.trim().is_empty() {
            self.run(script.to_string(), cx);
        }
    }

    fn run(&mut self, sql: String, cx: &mut Context<Self>) {
        let answer = self.backend.run(self.number, &sql);
        let answer = self.learning_tx_state(answer, |report| report.tx_state, cx);
        self.output
            .update(cx, |output, cx| output.await_run(sql, answer, cx));
        cx.emit(ShowOutput);
    }

    fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.focus_handle(cx).focus(window, cx);
        // A selection may hold nothing but blanks and comments.
        let statement = self.statement_at_caret(cx);
        let Some(sql) = statement.filter(|sql| !df_sql::split(sql).is_empty()) else {
            return;
        };
        let answer = self.backend.explain(self.number, &sql);
        let answer = self.learning_tx_state(answer, |report| report.tx_state, cx);
        self.output
            .update(cx, |output, cx| output.await_plan(sql, answer, window, cx));
        cx.emit(ShowOutput);
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .items_center()
            .px_2()
            .py_1()
            .child(
                Button::new("run")
                    .primary()
                    .label("Run")
                    .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))),
            )
            .child(
                Button::new("run-script")
                    .label("Run script")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.focus_handle(cx).focus(window, cx);
                        this.run_script(cx);
                    })),
            )
            .child(
                Button::new("explain")
                    .label("Explain")
                    .on_click(cx.listener(|this, _, window, cx| this.explain(window, cx))),
            )
            .child(
                Button::new("stop")
                    .danger()
                    .label("Stop")
                    .on_click(cx.listener(|this, _, _, _| this.backend.stop(this.number))),
            )
            .child(self.transaction_controls(cx))
    }
}

impl EventEmitter<PanelEvent> for ConsolePanel {}

impl EventEmitter<CloseRequested> for ConsolePanel {}

impl EventEmitter<ShowOutput> for ConsolePanel {}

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

    fn dump(&self, _: &App) -> PanelState {
        let mut state = PanelState::new(PANEL_NAME);
        state.info = PanelInfo::panel(self.number.into());
        state
    }
}

impl Panel for ConsolePanel {
    // The close button is part of the title because the locked dock area offers
    // none of its own.
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().gap_1().child(self.name()).child(
            Button::new(("close-console", self.number))
                .icon(IconName::Close)
                .xsmall()
                .ghost()
                .tab_stop(false)
                .on_click(cx.listener(|_, _, _, cx| {
                    // The click would otherwise also select the tab being closed.
                    cx.stop_propagation();
                    cx.emit(CloseRequested);
                })),
        )
    }
}

impl Render for ConsolePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().size_full().child(self.toolbar(cx)).child(
            div()
                .flex_1()
                .min_h_0()
                .child(Editor::new(&self.editor).size_full()),
        )
    }
}
