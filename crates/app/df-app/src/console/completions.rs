//! Keyword completion in the console's editor.

use anyhow::Result;
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    TextEdit,
};

const KEYWORDS: [&str; 16] = [
    "select", "from", "where", "group", "by", "order", "limit", "insert", "into", "values",
    "update", "set", "delete", "join", "left", "commit",
];

#[derive(Debug)]
pub(super) struct SqlCompletions;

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
