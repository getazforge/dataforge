use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{CompletionProvider, Editor, EditorState, Rope, RopeExt};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    TextEdit,
};

/// Statements in the console's initial script, to test a long document.
const SCRIPT_STATEMENTS: usize = 5_000;
const KEYWORDS: [&str; 16] = [
    "select", "from", "where", "group", "by", "order", "limit", "insert", "into", "values",
    "update", "set", "delete", "join", "left", "commit",
];

/// SQL console stand-in: a highlighted editor with keyword and table completion.
pub struct ConsolePanel {
    focus_handle: FocusHandle,
    pub editor: Entity<EditorState>,
}

impl ConsolePanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .line_number(true)
                .default_value(initial_script())
        });
        editor.update(cx, |state, _| {
            state.lsp_mut().completion_provider = Some(Rc::new(SqlCompletions::new()));
        });
        Self {
            focus_handle: cx.focus_handle(),
            editor,
        }
    }
}

fn initial_script() -> String {
    (0..SCRIPT_STATEMENTS)
        .map(|ix| {
            format!(
                "select id, customer, amount from sales.orders where id = {ix} and status <> 'cancelled';\n"
            )
        })
        .collect()
}

struct SqlCompletions {
    items: Vec<(String, CompletionItemKind)>,
}

impl SqlCompletions {
    fn new() -> Self {
        let keywords = KEYWORDS.iter().map(|k| (k.to_string(), CompletionItemKind::KEYWORD));
        let tables = (0..200).map(|ix| (format!("table_{ix:05}"), CompletionItemKind::CLASS));
        Self {
            items: keywords.chain(tables).collect(),
        }
    }
}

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
        let range = lsp_types::Range::new(text.offset_to_position(start), text.offset_to_position(offset));
        let items = self
            .items
            .iter()
            .filter(|(label, _)| label.starts_with(&prefix))
            .take(50)
            .map(|(label, kind)| CompletionItem {
                label: label.clone(),
                kind: Some(*kind),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(range, label.clone()))),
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
        "console"
    }
}

impl Render for ConsolePanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Editor::new(&self.editor).size_full()
    }
}
