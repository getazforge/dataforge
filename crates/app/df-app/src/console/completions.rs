//! The console editor's completion: what the core offers at the caret, on every engine but
//! SQLite and Redis, and on SQL the keywords that match the word being typed.

use std::cell::Cell;

use anyhow::Result;
use df_core::completion::{Suggestion, SuggestionKind};
use df_driver_api::Engine;
use df_sql::Dialect;
use df_sql::keywords::{is_plain_keyword, plain_keywords};
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, Range, TextEdit,
};

use crate::backend::Backend;
use crate::explorer::{Connection, ExplorerPanel};
use crate::preferences;

/// The keywords offered before the others: the ones typed most.
const FIRST: [&str; 16] = [
    "select", "from", "where", "group", "by", "order", "limit", "insert", "into", "values",
    "update", "set", "delete", "join", "left", "commit",
];

#[derive(Debug)]
pub(super) struct ConsoleCompletions {
    /// `None` for a source whose names the core does not complete, or while there is none.
    core: Option<Backend>,
    /// The console it completes, whose session says the database it is in.
    console: u64,
    /// Knows whether the source is connected.
    explorer: WeakEntity<ExplorerPanel>,
    /// The dialect whose keywords are offered. `None` for MongoDB, whose expressions have
    /// none and name things in other places.
    dialect: Option<Dialect>,
    /// Where the word starts that the shortcut asked about, which typing goes on
    /// narrowing when it does not complete on its own.
    asked: Cell<Option<usize>>,
}

impl ConsoleCompletions {
    /// `dialect` is `None` for MongoDB.
    pub(super) fn new(
        backend: &Backend,
        console: u64,
        dialect: Option<Dialect>,
        explorer: WeakEntity<ExplorerPanel>,
    ) -> Self {
        let engine = backend.source().map(|source| source.engine);
        let known =
            matches!(engine, Ok(engine) if !matches!(engine, Engine::Sqlite | Engine::Redis));
        Self {
            core: known.then(|| backend.clone()),
            console,
            explorer,
            dialect,
            asked: Cell::new(None),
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
        context: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let start = word_start(text, offset);
        let invoked = context.trigger_kind == CompletionTriggerKind::INVOKED;
        if invoked {
            self.asked.set(Some(start));
        } else if !preferences::get(cx).complete_while_typing && self.asked.get() != Some(start) {
            // The user went on to something else: the menu closes.
            self.asked.set(None);
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let word = text.slice(start..offset).to_string().to_lowercase();
        let range = Range::new(
            text.offset_to_position(start),
            text.offset_to_position(offset),
        );
        let before = text.slice(0..start).to_string();
        // A column or a function written on its own waits for a word that is no keyword, as
        // keywords do: the menu would take the Enter that only breaks the line.
        let in_expressions = invoked
            || self.dialect.is_none_or(|dialect| {
                before.ends_with('.') || (!word.is_empty() && !is_plain_keyword(dialect, &word))
            });
        let (keywords, named) = match self.dialect {
            None => (Vec::new(), names_in_documents(&before, &word)),
            // What follows a dot is a name.
            Some(_) if before.ends_with('.') => (Vec::new(), true),
            // Elsewhere a name follows a space, or starts after what a column can follow.
            Some(dialect) => (
                keyword_items(dialect, &word, range),
                before.ends_with(char::is_whitespace)
                    || (!word.is_empty() && before.ends_with(|c| "(,=<>+-*/%|&!".contains(c))),
            ),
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
        let answer = core.complete(self.console, before + &rest, start);
        cx.spawn(async move |_| {
            // A core that cannot answer leaves the keywords.
            let suggestions = answer.await.unwrap_or_default();
            let items = suggestions
                .into_iter()
                .filter(|suggestion| suggestion.name.to_lowercase().starts_with(&word))
                .filter(|suggestion| {
                    in_expressions
                        || !matches!(
                            suggestion.kind,
                            SuggestionKind::Column { .. } | SuggestionKind::Function
                        )
                })
                .map(|suggestion| item(suggestion, &word, range))
                .chain(keywords)
                .collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    /// Any typed text: what follows it may be a place for names, and otherwise the empty
    /// answer closes the menu left open for the word before.
    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        !new_text.is_empty()
            && (preferences::get(cx).complete_while_typing || self.asked.get().is_some())
    }
}

/// A column is listed by its name, beside its type; the rest by the text they insert,
/// beside what they are.
fn item(suggestion: Suggestion, word: &str, range: Range) -> CompletionItem {
    let inserted = suggestion.insert.clone();
    let (label, detail) = match suggestion.kind {
        // One inserted with its table is listed so: another table has the same name.
        SuggestionKind::Column { type_name }
            if inserted.contains('.') && !suggestion.name.contains('.') =>
        {
            (inserted, type_name)
        }
        SuggestionKind::Column { type_name } => (suggestion.name, type_name),
        SuggestionKind::Join => (inserted, "join".to_owned()),
        SuggestionKind::Table => (inserted, "table".to_owned()),
        SuggestionKind::View => (inserted, "view".to_owned()),
        SuggestionKind::MaterializedView => (inserted, "materialized view".to_owned()),
        SuggestionKind::Function => (called(inserted), "function".to_owned()),
        SuggestionKind::Procedure => (called(inserted), "procedure".to_owned()),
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

/// A routine's name as listed, without the parenthesis that accepting it opens.
fn called(inserted: String) -> String {
    inserted.trim_end_matches('(').to_owned()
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

/// None until a word is started, nor once it is a keyword: Enter then ends the line instead
/// of making it another.
fn keyword_items(dialect: Dialect, word: &str, range: Range) -> Vec<CompletionItem> {
    if word.is_empty() || is_plain_keyword(dialect, word) {
        return Vec::new();
    }
    let mut others: Vec<_> = plain_keywords(dialect)
        .filter(|keyword| !FIRST.contains(keyword))
        .collect();
    others.sort_unstable();
    FIRST
        .into_iter()
        .chain(others)
        .filter(|keyword| keyword.starts_with(word))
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
