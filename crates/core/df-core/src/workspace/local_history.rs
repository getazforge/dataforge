//! The revisions of a console's text, and the line diff between one of them and the text
//! as it is now. Plain data: the caller records each change and decides when the history
//! is saved.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// How many revisions a console keeps. Each holds the whole text and the project file is
/// rewritten on every save, so this bounds it: 50 revisions of a 10 kB script are 500 kB.
pub const REVISIONS_PER_CONSOLE: usize = 50;

/// A console's text as one change left it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub text: String,
    /// In UTC, as every `SystemTime`.
    pub recorded_at: SystemTime,
    /// The name of the change that produced the text, such as a refactoring's.
    pub label: Option<String>,
}

/// A line of a diff, without its line break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLine<'a> {
    Unchanged(&'a str),
    Removed(&'a str),
    Added(&'a str),
}

/// A console's revisions, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LocalHistory {
    revisions: Vec<Revision>,
}

impl LocalHistory {
    /// Adds `revision` as the latest, dropping the oldest past
    /// [`REVISIONS_PER_CONSOLE`]. A text equal to the latest one is no change: it is not
    /// added, and `false` says so.
    pub fn record(&mut self, revision: Revision) -> bool {
        if self
            .revisions
            .last()
            .is_some_and(|latest| latest.text == revision.text)
        {
            return false;
        }
        self.revisions.push(revision);
        let excess = self.revisions.len().saturating_sub(REVISIONS_PER_CONSOLE);
        self.revisions.drain(..excess);
        true
    }

    /// Every revision kept, oldest first; its position is its number.
    pub fn revisions(&self) -> &[Revision] {
        &self.revisions
    }

    /// What changed from revision `number` to `current`. `None` without that revision.
    pub fn diff<'a>(&'a self, number: usize, current: &'a str) -> Option<Vec<DiffLine<'a>>> {
        self.revert_text(number)
            .map(|text| diff_lines(text, current))
    }

    /// The text to put back in the console to revert to revision `number`.
    pub fn revert_text(&self, number: usize) -> Option<&str> {
        self.revisions
            .get(number)
            .map(|revision| revision.text.as_str())
    }
}

/// The text split at each `\n`, so that a final line break shows as one more, empty,
/// line and no change between two texts goes unseen. An empty text has no lines.
fn lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').collect()
    }
}

/// The diff that keeps the longest common subsequence of lines. Where lines were
/// replaced, the removed ones come first.
fn diff_lines<'a>(old: &'a str, new: &'a str) -> Vec<DiffLine<'a>> {
    let (old, new) = (lines(old), lines(new));
    // The common start and end stay out of the table, which grows with the product of
    // what is left: an edit in one place of a long script compares only that place.
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[start..old.len() - end];
    let b = &new[start..new.len() - end];

    // `common[i * width + j]` is the length of the longest common subsequence of
    // `a[i..]` and `b[j..]`.
    let width = b.len() + 1;
    let mut common = vec![0usize; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * width + j] = if a[i] == b[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }

    let unchanged = |line: &&'a str| DiffLine::Unchanged(line);
    let mut diff: Vec<DiffLine> = old[..start].iter().map(unchanged).collect();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            diff.push(DiffLine::Unchanged(a[i]));
            (i, j) = (i + 1, j + 1);
        } else if i < a.len()
            && (j == b.len() || common[(i + 1) * width + j] >= common[i * width + j + 1])
        {
            diff.push(DiffLine::Removed(a[i]));
            i += 1;
        } else {
            diff.push(DiffLine::Added(b[j]));
            j += 1;
        }
    }
    diff.extend(old[old.len() - end..].iter().map(unchanged));
    diff
}
