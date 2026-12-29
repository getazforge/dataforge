//! The console editor's completion: what the core offers at the caret, on PostgreSQL and
//! MongoDB, and on SQL the keywords that match the word being typed.

use anyhow::Result;
use df_core::completion::{Suggestion, SuggestionKind};
use df_driver_api::Engine;
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Range, TextEdit,
};

use crate::backend::Backend;
use crate::explorer::{Connection, ExplorerPanel};

const KEYWORDS: [&str; 16] = [
    "select", "from", "where", "group", "by", "order", "limit", "insert", "into", "values",
    "update", "set", "delete", "join", "left", "commit",
];

#[derive(Debug)]
pub(super) struct ConsoleCompletions {
    /// `None` unless the source is MongoDB or PostgreSQL, whose naming rules the core
    /// reads and quotes names by.
    core: Option<Backend>,
    /// MongoDB's expressions have no keywords, and name things in other places.
    documents: bool,
    /// Knows whether the source is connected.
    explorer: WeakEntity<ExplorerPanel>,
}

impl ConsoleCompletions {
    pub(super) fn new(backend: &Backend, explorer: WeakEntity<ExplorerPanel>) -> Self {
        let engine = backend.source().map(|source| source.engine);
        let known = matches!(engine, Ok(Engine::Postgres | Engine::MongoDb));
        Self {
            core: known.then(|| backend.clone()),
            documents: engine == Ok(Engine::MongoDb),
            explorer,
        }
    }

    /// Typing does not connect a source the user has disconnected.
    fn is_connected(&self, core: &Backend, cx: &App) -> bool {
        self.explorer.upgrade().is_some_and(|explorer| {
            explorer.read(cx).connection(core.key()) != Some(Connection::Closed)
        })
    }
}

impl CompletionProvider for ConsoleCompletions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let start = word_start(text, offset);
        let word = text.slice(start..offset).to_string().to_lowercase();
        let range = Range::new(
            text.offset_to_position(start),
            text.offset_to_position(offset),
        );
        let keywords = match self.documents {
            true => Vec::new(),
            false => keyword_items(&word, range),
        };
        let before = text.slice(0..start).to_string();
        let named = match self.documents {
            true => names_in_documents(&before, &word),
            // A name is only ever offered after a dot or a space.
            false => before.ends_with(|c: char| c == '.' || c.is_whitespace()),
        };
        let core = self
            .core
            .as_ref()
            .filter(|_| named)
            .filter(|core| self.is_connected(core, cx));
        let Some(core) = core else {
            return Task::ready(Ok(CompletionResponse::Array(keywords)));
        };
        // The core is asked where the word starts, without it: it knows `from` and `join`
        // only up to the first letter, and would keep the word from being a new alias.
        let rest = text.slice(offset..text.len()).to_string();
        let answer = core.complete(before + &rest, start);
        cx.spawn(async move |_| {
            // A core that cannot answer leaves the keywords.
            let suggestions = answer.await.unwrap_or_default();
            let items = suggestions
                .into_iter()
                .filter(|suggestion| suggestion.name.to_lowercase().starts_with(&word))
                .map(|suggestion| item(suggestion, &word, range))
                .chain(keywords)
                .collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    /// Any typed text: what follows it may be a place for names, and otherwise the empty
    /// answer closes the menu left open for the word before.
    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        !new_text.is_empty()
    }
}

/// A column is listed by its name, beside its type; the rest by the text they insert,
/// beside what they are.
fn item(suggestion: Suggestion, word: &str, range: Range) -> CompletionItem {
    let inserted = suggestion.insert.clone();
    let (label, detail) = match suggestion.kind {
        SuggestionKind::Column { type_name } => (suggestion.name, type_name),
        SuggestionKind::Join => (inserted, "join".to_owned()),
        SuggestionKind::Table => (inserted, "table".to_owned()),
        SuggestionKind::View => (inserted, "view".to_owned()),
        SuggestionKind::MaterializedView => (inserted, "materialized view".to_owned()),
        SuggestionKind::Collection => (suggestion.name, "collection".to_owned()),
        SuggestionKind::Method => (suggestion.name, "method".to_owned()),
    };
    // The menu paints as many bytes of the label as this has.
    let matched = if label.to_lowercase().starts_with(word) {
        word
    } else {
        ""
    };
    CompletionItem {
        filter_text: Some(matched.to_owned()),
        label,
        detail: Some(detail),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
            range,
            suggestion.insert,
        ))),
        ..Default::default()
    }
}

/// Whether an expression may name something after `before`. A bracket, a comma or a space
/// offers nothing until a word is started: the menu would take the Enter that only breaks
/// the line.
fn names_in_documents(before: &str, word: &str) -> bool {
    before.ends_with(['.', '"', '\''])
        || before.ends_with("\"$")
        || before.ends_with("'$")
        || (!word.is_empty()
            && before.ends_with(|c: char| matches!(c, '{' | ',' | '(') || c.is_whitespace()))
}

/// None until a word is started.
fn keyword_items(word: &str, range: Range) -> Vec<CompletionItem> {
    KEYWORDS
        .iter()
        .filter(|keyword| !word.is_empty() && keyword.starts_with(word))
        .map(|keyword| CompletionItem {
            label: keyword.to_string(),
            kind: Some(CompletionItemKind::KEYWORD),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                range,
                keyword.to_string(),
            ))),
            ..Default::default()
        })
        .collect()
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
