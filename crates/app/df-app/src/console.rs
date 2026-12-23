use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelInfo, PanelState};
use gpui_kit::component::input::{CompletionProvider, Editor, EditorState, Rope, RopeExt};
use gpui_kit::component::{IconName, Sizable, h_flex, v_flex};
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

/// The name the console goes by in a captured layout. Its number, saved next to it,
/// tells the consoles apart.
pub const PANEL_NAME: &str = "ConsolePanel";

/// The close button of the console's tab was clicked.
pub struct CloseRequested;

/// SQL console: a highlighted editor with keyword completion. Run sends the statement
/// under the caret, or the selection, to the core's query tab and shows its result in
/// the grid; Stop cancels it on the server.
pub struct ConsolePanel {
    number: u64,
    editor: Entity<EditorState>,
    backend: Backend,
    grid: Entity<GridPanel>,
}

impl ConsolePanel {
    pub fn new(
        number: u64,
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
            number,
            editor,
            backend,
            grid,
        }
    }

    pub fn name(&self) -> SharedString {
        format!("Console {}", self.number).into()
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        // Buttons take no focus, and the console that runs is the
                        // one the status bar and a new tab should follow.
                        this.editor.focus_handle(cx).focus(window, cx);
                        this.run(cx);
                    })),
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

impl EventEmitter<CloseRequested> for ConsolePanel {}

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
