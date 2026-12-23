//! Operations on whole lines: toggle line comment, duplicate and join.

use std::collections::BTreeSet;
use std::ops::Range;

use df_sql::Dialect;

use super::Buffer;

impl Buffer {
    /// Comments out every line a selection touches, or uncomments them when all of
    /// them that are not blank are comments. A lone caret then moves down a line.
    pub fn toggle_line_comment(&mut self, dialect: Dialect) {
        let marker = dialect.line_comment_marker();
        let starts: BTreeSet<usize> = self
            .selections
            .iter()
            .flat_map(|selection| self.line_starts(selection))
            .collect();
        let lines = || {
            starts
                .iter()
                .map(|&start| (start, &self.text[start..self.line_end(start)]))
        };
        let mut written = lines()
            .filter(|(_, line)| !line.trim().is_empty())
            .peekable();
        let uncomment = written.peek().is_some()
            && written.all(|(_, line)| line.trim_start().starts_with(marker));
        let edits = lines()
            .filter_map(|(start, line)| {
                if !uncomment {
                    return Some((start..start, format!("{marker} ")));
                }
                let after = line.trim_start().strip_prefix(marker)?;
                let at = start + line.len() - line.trim_start().len();
                let len = marker.len() + usize::from(after.starts_with(' '));
                Some((at..at + len, String::new()))
            })
            .collect();

        let lone_caret = match self.selections.as_slice() {
            [caret] if caret.is_empty() => Some(self.position(caret.end)),
            _ => None,
        };
        self.apply(edits);
        if let Some((line, column)) = lone_caret
            && let Some(offset) = self.offset_at(line + 1, column)
        {
            self.put_caret(offset);
        }
    }

    /// Copies each selection after itself and selects the copy. A caret copies its
    /// line below and moves to the same column of the copy.
    pub fn duplicate(&mut self) {
        // Where to insert, what, and the part of it to select afterwards.
        let mut copies: Vec<(usize, String, Range<usize>)> = self
            .selections
            .iter()
            .map(|selection| {
                if selection.is_empty() {
                    let start = self.line_start(selection.end);
                    let end = self.line_end(start);
                    let caret = 1 + selection.end - start;
                    let copy = format!("\n{}", &self.text[start..end]);
                    (end, copy, caret..caret)
                } else {
                    let copy = self.text[selection.clone()].to_owned();
                    (selection.end, copy, 0..selection.len())
                }
            })
            .collect();
        copies.sort_by_key(|(at, ..)| *at);
        // Two carets on one line duplicate it once.
        copies.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        let (edits, selected): (Vec<_>, Vec<_>) = copies
            .into_iter()
            .map(|(at, copy, selected)| ((at..at, copy), selected))
            .unzip();
        let inserted = self.apply(edits);
        self.selections = inserted
            .into_iter()
            .zip(selected)
            .map(|(copy, selected)| copy.start + selected.start..copy.start + selected.end)
            .collect();
    }

    /// Joins the lines of each selection, or the caret's line with the next one, with
    /// a single space where they met and the caret before it.
    pub fn join_lines(&mut self) {
        // Byte ranges of the lines to join; ranges sharing a line are one.
        let mut blocks: Vec<Range<usize>> = Vec::new();
        for selection in &self.selections {
            let starts = self.line_starts(selection);
            let (first, last) = (starts[0], starts[starts.len() - 1]);
            let mut end = self.line_end(last);
            if first == last && end < self.text.len() {
                end = self.line_end(end + 1);
            }
            match blocks.last_mut() {
                Some(block) if first <= block.end => block.end = block.end.max(end),
                _ => blocks.push(first..end),
            }
        }

        let (edits, carets): (Vec<_>, Vec<_>) = blocks
            .into_iter()
            .filter(|block| self.text[block.clone()].contains('\n'))
            .map(|block| {
                let (joined, caret) = joined(&self.text[block.clone()]);
                ((block, joined), caret)
            })
            .unzip();
        if edits.is_empty() {
            return;
        }
        let inserted = self.apply(edits);
        self.selections = inserted
            .into_iter()
            .zip(carets)
            .map(|(line, caret)| line.start + caret..line.start + caret)
            .collect();
    }

    fn line_start(&self, offset: usize) -> usize {
        self.text[..offset].rfind('\n').map_or(0, |at| at + 1)
    }

    /// The offset of the newline that ends the line, or the end of the text.
    fn line_end(&self, offset: usize) -> usize {
        self.text[offset..]
            .find('\n')
            .map_or(self.text.len(), |at| offset + at)
    }

    /// The start of every line `selection` touches; one that ends before the first
    /// character of a line does not touch it. Never empty.
    fn line_starts(&self, selection: &Range<usize>) -> Vec<usize> {
        let mut starts = vec![self.line_start(selection.start)];
        starts.extend(
            self.text[selection.clone()]
                .match_indices('\n')
                .map(|(at, _)| selection.start + at + 1)
                .filter(|&start| start < selection.end),
        );
        starts
    }

    /// The 0-based line and column, in characters, of `offset`.
    fn position(&self, offset: usize) -> (usize, usize) {
        let line = self.text[..offset].matches('\n').count();
        let column = self.text[self.line_start(offset)..offset].chars().count();
        (line, column)
    }

    /// The offset of a 0-based line and column, the column cut to the line's length;
    /// `None` past the last line.
    fn offset_at(&self, line: usize, column: usize) -> Option<usize> {
        let mut start = 0;
        for _ in 0..line {
            start += self.text[start..].find('\n')? + 1;
        }
        let text = &self.text[start..self.line_end(start)];
        let within = text
            .char_indices()
            .nth(column)
            .map_or(text.len(), |(at, _)| at);
        Some(start + within)
    }
}

/// The lines of `block` as one, and the offset where the first two met. Indentation
/// and trailing blanks at each seam give way to one space, none next to a blank line.
fn joined(block: &str) -> (String, usize) {
    let mut lines = block.split('\n').peekable();
    let mut result = lines.next().unwrap_or_default().to_owned();
    let mut first_seam = None;
    while let Some(line) = lines.next() {
        result.truncate(result.trim_end().len());
        let seam = result.len();
        first_seam.get_or_insert(seam);
        let mut line = line.trim_start();
        if lines.peek().is_some() {
            line = line.trim_end();
        }
        if !result.is_empty() && !line.is_empty() {
            result.push(' ');
        }
        result.push_str(line);
    }
    (result, first_seam.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use df_sql::Dialect;

    use super::super::Buffer;
    use super::super::testing::{buffer, marked};

    /// Buffer before and after.
    type Case<'a> = (&'a str, &'a str);

    fn check(cases: &[Case<'_>], operation: impl Fn(&mut Buffer)) {
        for &(before, after) in cases {
            let mut buffer = buffer(before);
            operation(&mut buffer);
            assert_eq!(marked(&buffer), after, "{before:?}");
        }
    }

    #[test]
    fn toggles_line_comments() {
        check(
            &[
                ("|", "-- |"),
                ("|a\nb", "-- a\n|b"),
                ("-- |a\nb", "a\nb|"),
                // The last line has nowhere to move down to.
                ("a\n|b", "a\n-- |b"),
                ("a\n-- b|", "a\nb|"),
                ("a\n|", "a\n-- |"),
                // The column is kept, up to the length of the next line.
                ("ab|c\nx", "-- abc\nx|"),
                ("ñ|a\nñu", "-- ña\nñ|u"),
                ("  --a|\nb", "  a\nb|"),
                ("[a\nb]\nc", "-- [a\n-- b]\nc"),
                // A selection ending where a line starts leaves that line alone.
                ("[a\n]b", "-- [a\n]b"),
                // A mix of comments and code is commented once more.
                ("[-- a\nb]", "-- [-- a\n-- b]"),
                ("[-- a\n\n  -- b]", "[a\n\n  b]"),
                ("|a\n|b", "-- |a\n-- |b"),
            ],
            |buffer| buffer.toggle_line_comment(Dialect::Postgres),
        );
    }

    #[test]
    fn duplicates_lines_and_selections() {
        check(
            &[
                ("|", "\n|"),
                ("a|b\nc", "ab\na|b\nc"),
                ("a\nb|", "a\nb\nb|"),
                ("a\n|", "a\n\n|"),
                ("[ab] c", "ab[ab] c"),
                ("[a\nb]\nc", "a\nb[a\nb]\nc"),
                ("|a|b\nc", "ab\n|ab\nc"),
                ("a|\nb|", "a\na|\nb\nb|"),
            ],
            Buffer::duplicate,
        );
    }

    #[test]
    fn joins_lines() {
        check(
            &[
                ("|", "|"),
                ("a|b", "a|b"),
                // The last line has no next one.
                ("a\n|b", "a\n|b"),
                ("|a\nb\nc", "a| b\nc"),
                ("a  |\n    b  \nc", "a| b  \nc"),
                ("|a\n\nb", "a|\nb"),
                ("|\n  b", "|b"),
                ("[a\n  b\n  c]\nd", "a| b c\nd"),
                ("[a\n   \nb]", "a| b"),
                ("[a\n]b", "a| b"),
                // Carets on consecutive lines join them all.
                ("|a\n|b\nc", "a| b c"),
                ("|a\nb\n|c\nd", "a| b\nc| d"),
            ],
            Buffer::join_lines,
        );
    }
}
