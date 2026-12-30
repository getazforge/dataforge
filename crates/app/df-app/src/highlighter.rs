//! Highlighting and folding of SQL in the dialect it is written in, from the tokens the
//! statements are split by: what looks like a comment here is one when it runs.

#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use df_sql::Dialect;
use df_sql::keywords::plain_keywords;
use df_sql::lexer::{Token, TokenKind, tokenize_as};
use df_sql::splitter::{Statement, split_tokens};
use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope, RopeExt,
};
use gpui_kit::{Context, HighlightStyle, SharedString, Window};

/// The language of an editor that holds SQL, whatever its dialect.
const SQL: &str = "sql";

/// The keywords a table's name comes after.
const BEFORE_TABLE: [&str; 5] = ["from", "into", "join", "table", "update"];

/// Highlights what `editor` holds as `dialect`; as plain text without one.
pub fn highlight(
    editor: &mut EditorState,
    dialect: Option<Dialect>,
    cx: &mut Context<EditorState>,
) {
    let Some(dialect) = dialect else {
        return editor.set_highlighter("text", cx);
    };
    let highlighter = move |language: &str| {
        (language == SQL).then(|| Box::new(SqlHighlighter::new(dialect)) as Box<_>)
    };
    editor.set_highlighter_factory(Rc::new(highlighter), cx);
    editor.set_highlighter(SQL, cx);
}

struct SqlHighlighter {
    dialect: Dialect,
    keywords: HashSet<&'static str>,
    /// The bytes that have a style and its name in the theme, in order.
    styled: Vec<(Range<usize>, &'static str)>,
    /// The bytes that fold: each statement, and what is between parentheses.
    blocks: Vec<Block>,
}

struct Block {
    span: Range<usize>,
    /// Its last line has more than the end of it, and stays in sight.
    keeps_last_line: bool,
}

impl SqlHighlighter {
    fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            keywords: plain_keywords(dialect).collect(),
            styled: Vec::new(),
            blocks: Vec::new(),
        }
    }

    fn read(&mut self, text: &str, folding: bool) {
        let mut tokens = tokenize_as(self.dialect, text);
        tokens.retain(|token| token.kind != TokenKind::Whitespace);
        self.style(&tokens, text);
        self.blocks.clear();
        if folding {
            self.blocks = parentheses(&tokens);
            let statements = split_tokens(&tokens, text);
            self.blocks
                .extend(statements.iter().enumerate().map(|(i, statement)| {
                    let next = statements.get(i + 1);
                    let shares = |next: &Statement| {
                        !text[statement.span.end..next.span.start].contains('\n')
                    };
                    Block {
                        span: statement.span.clone(),
                        keeps_last_line: next.is_some_and(shares),
                    }
                }));
        }
    }

    fn style(&mut self, tokens: &[Token], text: &str) {
        self.styled.clear();
        let mut word = String::new();
        let mut table_follows = false;
        let mut after_table = false;
        for (i, token) in tokens.iter().enumerate() {
            let qualified = i > 0 && tokens[i - 1].text(text) == ".";
            let named = matches!(token.kind, TokenKind::Word | TokenKind::QuotedIdent);
            word.clear();
            if token.kind == TokenKind::Word && !qualified {
                word.extend(token.text(text).chars().map(|c| c.to_ascii_lowercase()));
            }
            let style = match token.kind {
                TokenKind::Comment => Some("comment"),
                TokenKind::String => Some("string"),
                TokenKind::Number => Some("number"),
                TokenKind::Word if self.keywords.contains(word.as_str()) => Some("keyword"),
                _ if named && table_follows => Some("type"),
                TokenKind::Word if opens(tokens.get(i + 1)) => Some("function"),
                _ => None,
            };
            // Between the keyword and the name come only other keywords, as in `if not
            // exists`, and comments. A dot leads from a schema to its table.
            if style != Some("comment") {
                table_follows = match style {
                    Some("keyword") => table_follows || BEFORE_TABLE.contains(&word.as_str()),
                    _ => after_table && token.text(text) == ".",
                };
                after_table = style == Some("type");
            }
            self.styled
                .extend(style.map(|style| (token.span.clone(), style)));
        }
    }
}

fn opens(token: Option<&Token>) -> bool {
    token.is_some_and(|token| token.kind == TokenKind::OpenParen)
}

/// What is between each pair of parentheses, with them.
fn parentheses(tokens: &[Token]) -> Vec<Block> {
    let mut open = Vec::new();
    let mut blocks = Vec::new();
    for token in tokens {
        match token.kind {
            TokenKind::OpenParen => open.push(token.span.start),
            TokenKind::CloseParen => blocks.extend(open.pop().map(|start| Block {
                span: start..token.span.end,
                keeps_last_line: true,
            })),
            // What was not closed by then never is.
            TokenKind::Semicolon => open.clear(),
            _ => {}
        }
    }
    blocks
}

impl InputHighlighter for SqlHighlighter {
    fn language(&self) -> SharedString {
        SQL.into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        folding: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.read(&text.to_string(), folding);
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        if let Some((_, text)) = edits.last() {
            self.read(&text.to_string(), folding);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let first = self
            .styled
            .partition_point(|(span, _)| span.end <= range.start);
        let mut runs = Vec::new();
        let mut done = range.start;
        for (span, name) in &self.styled[first..] {
            if span.start >= range.end {
                break;
            }
            let (start, end) = (span.start.max(range.start), span.end.min(range.end));
            if done < start {
                runs.push((done..start, HighlightStyle::default()));
            }
            runs.push((start..end, resolver.style(name).unwrap_or_default()));
            done = end;
        }
        if done < range.end {
            runs.push((done..range.end, HighlightStyle::default()));
        }
        runs
    }

    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        let row = |offset| text.offset_to_point(offset).row;
        let mut folds: Vec<_> = self
            .blocks
            .iter()
            .filter_map(|block| {
                let (first, last) = (row(block.span.start), row(block.span.end));
                // A fold hides the lines between its two ends.
                let end = if block.keeps_last_line {
                    last
                } else {
                    last + 1
                };
                (last > first && end - first > 1).then(|| FoldRange::new(first, end))
            })
            .collect();
        // The editor draws one fold per line: the widest.
        folds.sort_by_key(|fold| (fold.start_line, Reverse(fold.end_line)));
        folds.dedup_by_key(|fold| fold.start_line);
        folds
    }
}
