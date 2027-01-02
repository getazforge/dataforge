//! Running and explaining the console's text.

use gpui_kit::*;

use df_core::ParamValues;
use df_core::query::{self, AtCaret};
use df_core::workspace::HistoryEntry;

use super::choose::OnStatement;
use super::{ConsolePanel, ShowOutput, parameters};
use crate::backend::RunReport;
use crate::production::{self, Question};
use crate::source_label;

impl ConsolePanel {
    /// What Run does: the console takes the focus and runs the statement under the
    /// caret or the selection, or asks which.
    pub fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Buttons take no focus, and the console that runs is the one the status bar
        // and a new tab should follow.
        self.editor.focus_handle(cx).focus(window, cx);
        self.on_statement_at_caret(Self::run, window, cx);
    }

    /// Does `then` with the selection, or else the statement of the caret's line. Between
    /// statements it asks which, and asked again takes the one highlighted.
    pub(super) fn on_statement_at_caret(
        &mut self,
        then: OnStatement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.take_choice(None, Some(then), window, cx) {
            return;
        }
        let editor = self.editor.read(cx);
        let selection = editor.selected_range();
        if !selection.is_empty() {
            let sql = editor.selected_value().to_string();
            return then(self, sql, selection.start, window, cx);
        }
        let script = editor.value();
        match query::at_caret(self.engine(), &script, editor.cursor()) {
            AtCaret::On(statement) => {
                let (sql, offset) = (statement.text.to_owned(), statement.span.start);
                then(self, sql, offset, window, cx);
            }
            AtCaret::Between(around) => {
                let around = around
                    .into_iter()
                    .map(|statement| (statement.span.start, statement.text.to_owned()))
                    .collect();
                self.offer_statements(around, then, window, cx);
            }
        }
    }

    pub(super) fn run_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let script = self.editor.read(cx).value();
        if !script.trim().is_empty() {
            self.run(script.to_string(), 0, window, cx);
        }
    }

    /// Runs `sql`, which starts at byte `offset` of the editor's text, once the user
    /// gave the values of its parameters.
    pub(super) fn run(
        &mut self,
        sql: String,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Suggestions left open would be drawn over a dialog that asks about the run.
        self.editor
            .update(cx, |editor, cx| editor.dismiss_completion_overlay(cx));
        let names = match query::parameters(self.engine(), &sql) {
            Ok(names) => names,
            Err(refused) => {
                let answer = std::future::ready(Err(refused.to_string()));
                return self.show_run(sql, answer, cx);
            }
        };
        if names.is_empty() {
            return self.confirm(sql, offset, ParamValues::new(), window, cx);
        }
        let console = cx.weak_entity();
        let run = move |values: ParamValues, window: &mut Window, cx: &mut App| {
            // A console closed meanwhile runs nothing.
            let _ = console.update(cx, |console, cx| {
                console.parameter_values.extend(values.clone());
                console.confirm(sql, offset, values, window, cx);
            });
        };
        parameters::ask(names, &self.parameter_values, run, window, cx);
    }

    /// Sends the run; one that [`production::question`] asks about, once the user agreed.
    fn confirm(
        &mut self,
        sql: String,
        offset: usize,
        values: ParamValues,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.backend.source_name();
        let question = production::question(&source, self.engine(), &sql, cx);
        let send = move |console: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            console.send(sql.clone(), offset, values.clone(), window, cx);
        };
        self.once_agreed(question, send, window, cx);
    }

    /// Does `then`, once the user agreed to `question` when there is one.
    fn once_agreed(
        &mut self,
        question: Option<Question>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(question) = question else {
            return then(self, window, cx);
        };
        let console = cx.weak_entity();
        let run = move |window: &mut Window, cx: &mut App| {
            // A console closed meanwhile runs nothing.
            let _ = console.update(cx, |console, cx| then(console, window, cx));
        };
        production::ask(question, run, window, cx);
    }

    /// Something is sent: the explorer connects its source, and the console has a session.
    fn touch(&mut self, cx: &mut Context<Self>) {
        self.disconnected = false;
        cx.notify();
        self.explorer
            .update(cx, |explorer, cx| explorer.touch(self.backend.key(), cx));
    }

    fn send(
        &mut self,
        sql: String,
        offset: usize,
        values: ParamValues,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.touch(cx);
        let answer = self.backend.run(self.number, &sql, values);
        let answer = self.listing(&sql, answer, cx);
        let answer = self.learning_tx_state(answer, |report| report.tx_state, cx);
        let answer = self.noting_changes(answer, cx);
        let answer = self.recording(answer, cx);
        let answer = self.marking(&sql, offset, answer, cx);
        let answer = self.announcing(answer, window, cx);
        self.show_run(sql, answer, cx);
    }

    fn show_run(
        &self,
        sql: String,
        answer: impl Future<Output = Result<RunReport, String>> + 'static,
        cx: &mut Context<Self>,
    ) {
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
        // The source the run was sent to, whatever the console is on by the end.
        let data_source = self.backend.source_name();
        let engine = self.backend.engine();
        let kept = !source_label::of(&data_source, cx).no_history;
        let mut cx = cx.to_async();
        async move {
            let answer = answer.await;
            if let (Ok(report), true) = (&answer, kept) {
                // The history outlives every console, and goes only with the window.
                let _ = history.update(&mut cx, |history, cx| {
                    for result in &report.run.statements {
                        history.push(HistoryEntry::new(&data_source, engine, result));
                    }
                    cx.notify();
                });
            }
            answer
        }
    }

    pub(super) fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.focus_handle(cx).focus(window, cx);
        self.on_statement_at_caret(Self::explain_statement, window, cx);
    }

    fn explain_statement(
        &mut self,
        sql: String,
        _offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_explain(sql, false, window, cx);
    }

    pub(super) fn explain_analyzed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.focus_handle(cx).focus(window, cx);
        self.on_statement_at_caret(Self::analyze_statement, window, cx);
    }

    /// Explains by running, so one that may write is asked about on any source.
    fn analyze_statement(
        &mut self,
        sql: String,
        _offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Suggestions left open would be drawn over the dialog.
        self.editor
            .update(cx, |editor, cx| editor.dismiss_completion_overlay(cx));
        let source = self.backend.source_name();
        let question = production::write_question(&source, self.engine(), &sql, cx);
        let send = move |console: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            console.send_explain(sql.clone(), true, window, cx);
        };
        self.once_agreed(question, send, window, cx);
    }

    fn send_explain(
        &mut self,
        sql: String,
        analyze: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A selection may hold nothing but blanks and comments.
        if query::split(self.engine(), &sql).is_empty() {
            return;
        }
        self.touch(cx);
        let answer = self.backend.explain(self.number, &sql, analyze);
        let answer = self.listing(&sql, answer, cx);
        let answer = self.learning_tx_state(answer, |report| report.tx_state, cx);
        self.output
            .update(cx, |output, cx| output.await_plan(sql, answer, window, cx));
        cx.emit(ShowOutput);
    }
}
