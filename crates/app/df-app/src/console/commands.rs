//! The registry's commands that act on a console, wherever they are chosen: its keys, its
//! editor's menu, the palette or the main menu.

use df_core::ObjectPath;
use df_core::commands::Command;
use df_core::definition::definition_at;
use df_core::keymap::Action;
use df_core::plan::can_analyze;
use df_sql::Dialect;
use df_sql::references::name_at;
use gpui_kit::component::input::ShowCompletions;
use gpui_kit::*;

use super::reformat::Reformat;
use super::{ConsolePanel, Find, Replace};
use super::{DuplicateLine, JoinLines, ToggleCase, ToggleLineComment};
use crate::explorer::Node;
use crate::query_history::CONTEXT;
use crate::shortcuts;

actions!(console, [Execute, GoToDefinition, FindUsages, Document]);

/// The console wants an object shown in the explorer.
pub struct ShowObject(pub Node);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleCommand {
    Execute,
    RunScript,
    Explain,
    ExplainAnalyzed,
    Find,
    Replace,
    Complete,
    Reformat,
    ToggleLineComment,
    DuplicateLine,
    JoinLines,
    ToggleCase,
    GoToDefinition,
    FindUsages,
    Document,
}

impl ConsoleCommand {
    pub fn of(command: &Command) -> Option<Self> {
        [
            (Action::Execute.id(), Self::Execute),
            ("run_script", Self::RunScript),
            ("explain", Self::Explain),
            ("explain_analyzed", Self::ExplainAnalyzed),
            (Action::Find.id(), Self::Find),
            (Action::Replace.id(), Self::Replace),
            (Action::Complete.id(), Self::Complete),
            (Action::ReformatCode.id(), Self::Reformat),
            (Action::ToggleLineComment.id(), Self::ToggleLineComment),
            (Action::DuplicateLine.id(), Self::DuplicateLine),
            (Action::JoinLines.id(), Self::JoinLines),
            (Action::ToggleCase.id(), Self::ToggleCase),
            (Action::GoToDefinition.id(), Self::GoToDefinition),
            (Action::FindUsages.id(), Self::FindUsages),
            (Action::QuickDocumentation.id(), Self::Document),
        ]
        .into_iter()
        .find_map(|(id, console)| (command.id() == id).then_some(console))
    }
}

/// What the active console's caret offers. Without a console, nothing runs.
#[derive(Clone, Copy, Default)]
pub struct Available {
    open: bool,
    /// Its engine gives the plan of a statement it runs.
    analyzes: bool,
    /// The caret is on a name.
    name: bool,
    /// The name is an object the explorer has listed.
    object: bool,
}

impl Available {
    pub fn accepts(self, command: ConsoleCommand) -> bool {
        match command {
            ConsoleCommand::GoToDefinition | ConsoleCommand::Document => self.object,
            ConsoleCommand::FindUsages => self.name,
            ConsoleCommand::ExplainAnalyzed => self.analyzes,
            _ => self.open,
        }
    }
}

pub(super) fn bind_keys(cx: &mut App) {
    shortcuts::bind(Action::Execute, Execute, CONTEXT, cx);
    // The editor itself does it.
    shortcuts::bind(Action::Complete, ShowCompletions, CONTEXT, cx);
    shortcuts::bind(Action::GoToDefinition, GoToDefinition, CONTEXT, cx);
    shortcuts::bind(Action::FindUsages, FindUsages, CONTEXT, cx);
    shortcuts::bind(Action::QuickDocumentation, Document, CONTEXT, cx);
}

impl ConsolePanel {
    pub fn available(&self, cx: &App) -> Available {
        let editor = self.editor.read(cx);
        Available {
            open: true,
            analyzes: can_analyze(self.engine()),
            name: name_at(self.names_dialect(), &editor.value(), editor.cursor()).is_some(),
            object: self.definition(cx).is_some(),
        }
    }

    /// The console takes the focus and does `command`: the keys that follow, such as undo,
    /// are meant for it.
    pub fn run_command(
        &mut self,
        command: ConsoleCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.focus_handle(cx).focus(window, cx);
        match command {
            ConsoleCommand::Execute => self.on_statement_at_caret(Self::run, window, cx),
            ConsoleCommand::RunScript => self.run_script(window, cx),
            ConsoleCommand::Explain => self.explain(window, cx),
            ConsoleCommand::ExplainAnalyzed => self.explain_analyzed(window, cx),
            ConsoleCommand::Find => self.find(&Find, window, cx),
            ConsoleCommand::Replace => self.replace(&Replace, window, cx),
            ConsoleCommand::Complete => {
                self.editor
                    .update(cx, |editor, cx| editor.show_completions(window, cx));
            }
            ConsoleCommand::Reformat => self.reformat(&Reformat, window, cx),
            ConsoleCommand::ToggleLineComment => {
                self.toggle_line_comment(&ToggleLineComment, window, cx);
            }
            ConsoleCommand::DuplicateLine => self.duplicate(&DuplicateLine, window, cx),
            ConsoleCommand::JoinLines => self.join_lines(&JoinLines, window, cx),
            ConsoleCommand::ToggleCase => self.toggle_case(&ToggleCase, window, cx),
            ConsoleCommand::GoToDefinition => self.go_to_definition(cx),
            ConsoleCommand::FindUsages => self.find_usages(window, cx),
            ConsoleCommand::Document => {
                self.run_on_object(Action::QuickDocumentation, window, cx);
            }
        }
    }

    /// Handles the keys of the commands that no other module of the console does.
    pub(super) fn on_commands(&self, console: Div, cx: &mut Context<Self>) -> Div {
        console
            .on_action(cx.listener(|this, _: &Execute, window, cx| this.execute(window, cx)))
            .on_action(cx.listener(|this, _: &GoToDefinition, _, cx| this.go_to_definition(cx)))
            .on_action(cx.listener(|this, _: &FindUsages, window, cx| {
                this.find_usages(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Document, window, cx| {
                this.run_on_object(Action::QuickDocumentation, window, cx);
            }))
    }

    /// The dialect names are read in: PostgreSQL's for a text that is not SQL.
    fn names_dialect(&self) -> Dialect {
        self.dialect().unwrap_or(Dialect::Postgres)
    }

    fn definition<'a>(&self, cx: &'a App) -> Option<&'a ObjectPath> {
        let editor = self.editor.read(cx);
        let index = self.explorer.read(cx).index();
        let source = self.backend.key().to_string();
        definition_at(
            self.names_dialect(),
            &editor.value(),
            editor.cursor(),
            index,
            &source,
        )
    }

    fn go_to_definition(&mut self, cx: &mut Context<Self>) {
        if let Some(node) = self.definition(cx).map(Node::from) {
            cx.emit(ShowObject(node));
        }
    }

    /// Has the explorer run the command of `action` on the object under the caret; `false`
    /// when there is none it can run on.
    fn run_on_object(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(node) = self.definition(cx).map(Node::from) else {
            return false;
        };
        self.explorer.update(cx, |explorer, cx| {
            explorer.run_by_id(action.id(), &node, window, cx)
        })
    }

    /// Lists where the object under the caret is used. Any other name is found in the rest
    /// of the text.
    fn find_usages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.run_on_object(Action::FindUsages, window, cx) {
            return;
        }
        let editor = self.editor.read(cx);
        let Some(found) = name_at(self.names_dialect(), &editor.value(), editor.cursor()) else {
            return;
        };
        // The bar takes what is selected as its query.
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(found.name.span, cx)
        });
        self.find(&Find, window, cx);
    }
}
