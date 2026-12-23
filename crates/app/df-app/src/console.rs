use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{CompletionProvider, Editor, EditorState, Rope, RopeExt};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
use crate::dev_source;
use crate::grid::GridPanel;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    TextEdit,
};

const KEYWORDS: [&str; 16] = [
    "select", "from", "where", "group", "by", "order", "limit", "insert", "into", "values",
    "update", "set", "delete", "join", "left", "commit",
];

/// SQL console: a highlighted editor with keyword completion. Run sends the statement
/// under the caret, or the selection, to the core's query tab and shows its result in
/// the grid; Stop cancels it on the server.
pub struct ConsolePanel {
    focus_handle: FocusHandle,
    editor: Entity<EditorState>,
    backend: Backend,
    grid: Entity<GridPanel>,
}

impl ConsolePanel {
    pub fn new(
        backend: Backend,
        grid: Entity<GridPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .line_number(true)
                .default_value(dev_source::SCRIPT)
        });
        editor.update(cx, |state, _| {
            state.lsp_mut().completion_provider = Some(Rc::new(SqlCompletions));
        });
        Self {
            focus_handle: cx.focus_handle(),
            editor,
            backend,
            grid,
        }
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let selection = editor.selected_range();
        let sql = if selection.is_empty() {
            let script = editor.value();
            df_sql::statement_at(&script, editor.cursor())
                .map(|statement| statement.text.to_owned())
        } else {
            Some(editor.selected_value().to_string())
        };
        if let Some(sql) = sql {
            self.grid.update(cx, |grid, cx| grid.run(&sql, cx));
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .child(
                Button::new("run")
                    .primary()
                    .label("Run")
                    .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
            )
            .child(
                Button::new("stop")
                    .danger()
                    .label("Stop")
                    .on_click(cx.listener(|this, _, _, _| this.backend.stop())),
            )
    }
}

#[derive(Debug)]
struct SqlCompletions;

impl CompletionProvider for SqlCompletions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let start = word_start(text, offset);
        let prefix = text.slice(start..offset).to_string().to_lowercase();
        if prefix.is_empty() {
            return Task::ready(Ok(CompletionResponse::Array(vec![])));
        }
        let range = lsp_types::Range::new(
            text.offset_to_position(start),
            text.offset_to_position(offset),
        );
        let items = KEYWORDS
            .iter()
            .filter(|keyword| keyword.starts_with(&prefix))
            .map(|keyword| CompletionItem {
                label: keyword.to_string(),
                kind: Some(CompletionItemKind::KEYWORD),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                    range,
                    keyword.to_string(),
                ))),
                ..Default::default()
            })
            .collect();
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        new_text.chars().all(|c| c.is_alphanumeric() || c == '_')
    }
}

/// Byte offset where the identifier ending at `offset` starts.
fn word_start(text: &Rope, offset: usize) -> usize {
    let before = text.slice(0..offset).to_string();
    before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()
        .map_or(offset, |(ix, _)| ix)
}

impl EventEmitter<PanelEvent> for ConsolePanel {}

impl Focusable for ConsolePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ConsolePanel {
    fn panel_name(&self) -> &'static str {
        "ConsolePanel"
    }
}

impl Panel for ConsolePanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Console"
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
