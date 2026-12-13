use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{CompletionProvider, Editor, EditorState, Rope, RopeExt};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::backend::Backend;
use crate::grid::GridPanel;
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

/// Statements to try against the `shop` database.
const LIVE_SCRIPT: &str = "\
select * from sales.orders order by id;
select pg_sleep(5);
select pg_sleep(30);
select * from no_such_table;
select count(*) from sales.order_items;
";

/// SQL console: a highlighted editor with keyword and table completion. In live mode
/// Run sends the statement under the caret, or the selection, to the core's query tab
/// and shows its result in the grid; Stop cancels it on the server.
pub struct ConsolePanel {
    focus_handle: FocusHandle,
    pub editor: Entity<EditorState>,
    live: Option<(Backend, Entity<GridPanel>)>,
}

impl ConsolePanel {
    /// `live` is `None` in synthetic mode, which loads a 5 000-statement script.
    pub fn new(
        live: Option<(Backend, Entity<GridPanel>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let script = if live.is_some() {
            LIVE_SCRIPT.to_owned()
        } else {
            initial_script()
        };
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .line_number(true)
                .default_value(script)
        });
        editor.update(cx, |state, _| {
            state.lsp_mut().completion_provider = Some(Rc::new(SqlCompletions::new()));
        });
        Self {
            focus_handle: cx.focus_handle(),
            editor,
            live,
        }
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        let Some((_, grid)) = &self.live else {
            return;
        };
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
            grid.update(cx, |grid, cx| grid.run(&sql, cx));
        }
    }

    pub fn stop(&mut self) {
        if let Some((backend, _)) = &self.live {
            backend.stop();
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
                    .on_click(cx.listener(|this, _, _, _| this.stop())),
            )
            .child("runs the statement under the caret, or the selection")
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
        let keywords = KEYWORDS
            .iter()
            .map(|k| (k.to_string(), CompletionItemKind::KEYWORD));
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
        let range = lsp_types::Range::new(
            text.offset_to_position(start),
            text.offset_to_position(offset),
        );
        let items = self
            .items
            .iter()
            .filter(|(label, _)| label.starts_with(&prefix))
            .take(50)
            .map(|(label, kind)| CompletionItem {
                label: label.clone(),
                kind: Some(*kind),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                    range,
                    label.clone(),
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
        "console"
    }
}

impl Render for ConsolePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.live.is_some().then(|| self.toolbar(cx));
        v_flex().size_full().children(toolbar).child(
            div()
                .flex_1()
                .min_h_0()
                .child(Editor::new(&self.editor).size_full()),
        )
    }
}
