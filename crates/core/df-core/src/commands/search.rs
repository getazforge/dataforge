//! The command palette's search.

use super::{Command, commands};
use crate::keymap::{Keymap, Shortcut};

/// A command found by the palette, with the shortcut to show beside it.
#[derive(Debug)]
pub struct Match {
    pub command: &'static Command,
    pub shortcut: Option<Shortcut>,
}

/// How well a title matches, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// The query is the title, or is empty.
    Exact,
    Prefix,
    WordPrefix,
    Substring,
    /// The query's characters in order, the first one starting the title.
    FromStart,
    /// The same, the first one starting a later word.
    FromWord,
    Scattered,
}

/// The commands whose title holds the characters of `query` in order, ignoring case,
/// best first. Among equal matches the recently used come first, then registry order.
/// An empty query finds every command. `recent` holds ids, the latest first.
pub fn search(query: &str, recent: &[&str], keymap: &Keymap) -> Vec<Match> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = commands()
        .iter()
        .filter_map(|command| {
            let rank = rank(&command.title().to_lowercase(), &query)?;
            let used = recent.iter().position(|id| *id == command.id());
            Some(((rank, used.unwrap_or(usize::MAX)), command))
        })
        .collect();
    // A stable sort, so that ties keep the registry's order.
    found.sort_by_key(|(key, _)| *key);
    found
        .into_iter()
        .map(|(_, command)| Match {
            command,
            shortcut: command.shortcut(keymap),
        })
        .collect()
}

fn rank(title: &str, query: &str) -> Option<Rank> {
    if query.is_empty() || title == query {
        return Some(Rank::Exact);
    }
    if !in_order(title, query) {
        return None;
    }
    let later_words = || {
        title
            .match_indices(' ')
            .map(|(space, _)| &title[space + 1..])
    };
    let starts = |text: &str| text.chars().next() == query.chars().next();
    Some(if title.starts_with(query) {
        Rank::Prefix
    } else if later_words().any(|word| word.starts_with(query)) {
        Rank::WordPrefix
    } else if title.contains(query) {
        Rank::Substring
    } else if starts(title) {
        Rank::FromStart
    } else if later_words().any(|word| starts(word) && in_order(word, query)) {
        Rank::FromWord
    } else {
        Rank::Scattered
    })
}

/// Whether the characters of `query` appear in `text` in the same order.
fn in_order(text: &str, query: &str) -> bool {
    let mut text = text.chars();
    query.chars().all(|wanted| text.any(|c| c == wanted))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::keymap::Action;

    fn ids(query: &str, recent: &[&str]) -> Vec<&'static str> {
        search(query, recent, &Keymap::base())
            .iter()
            .map(|found| found.command.id())
            .collect()
    }

    #[test]
    fn every_command_is_reachable_by_its_title() {
        for command in commands() {
            for query in [command.title().to_owned(), command.title().to_uppercase()] {
                assert_eq!(ids(&query, &[]).first(), Some(&command.id()), "{query}");
            }
        }
    }

    #[test]
    fn matches_are_fuzzy_and_ranked() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            ("trnc", &[], &["truncate"]),
            // A title's start, then a later word's start, then the middle of a word.
            (
                "n",
                &[],
                &[
                    "new_query",
                    "new_table",
                    "new",
                    "new_query_file",
                    "copy_name",
                    "copy_qualified_name",
                    "open_data",
                    "quick_documentation",
                    "find_usages",
                    "generate_ddl",
                    "rename",
                    "truncate",
                    "run_script",
                    "explain",
                    "explain_analyzed",
                    "undo",
                    "find",
                    "sessions",
                    "find_object",
                    "go_to_definition",
                    "find_action",
                    "toggle_line_comment",
                    "duplicate_line",
                    "join_lines",
                    "save_layout_changes",
                    "restore_layout",
                    "split_down",
                    "move_to_other_pane",
                    "settings",
                    "clone_row",
                    "preview_changes",
                    "manage_columns",
                    "order_by_column",
                    "add_to_order",
                    "value_panel",
                ],
            ),
            // Recency orders equal matches and does not lift a worse one.
            (
                "find",
                &["find_action"],
                &["find", "find_action", "find_usages", "find_object"],
            ),
            (
                "new",
                &["new_query"],
                &[
                    "new",
                    "new_query",
                    "new_table",
                    "new_query_file",
                    "clone_row",
                ],
            ),
            ("  ", &["drop", "export"], &["drop", "export", "open_data"]),
            ("zzz", &["drop"], &[]),
        ];
        for (query, recent, expected) in cases {
            let found = ids(query, recent);
            let shown = if query.trim().is_empty() {
                &found[..expected.len()]
            } else {
                &found[..]
            };
            assert_eq!(shown, *expected, "{query:?} {recent:?}");
        }
    }

    #[test]
    fn an_empty_query_lists_recent_commands_and_then_the_registry() {
        let mut expected: Vec<_> = commands().iter().map(Command::id).collect();
        assert_eq!(ids("", &[]), expected);
        expected.retain(|id| *id != "drop");
        expected.insert(0, "drop");
        assert_eq!(ids("", &["drop", "no_such_command"]), expected);
    }

    #[test]
    fn a_match_carries_the_chord_of_the_keymap() {
        let keymap = Keymap::base();
        let chord = |query| search(query, &[], &keymap)[0].shortcut;
        assert_eq!(chord("open data"), keymap.shortcut(Action::OpenData));
        assert_eq!(chord("truncate"), None);
    }

    /// The bound of DG-INF-001: results appear within one frame.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "timing needs a release build")]
    fn search_of_the_registry_is_well_under_a_frame() {
        let keymap = Keymap::base();
        for query in ["", "e", "trnc", "copy qualified name", "no_such_command"] {
            let started = Instant::now();
            std::hint::black_box(search(query, &["drop", "export"], &keymap));
            let taken = started.elapsed();
            assert!(taken < Duration::from_millis(2), "{query}: {taken:?}");
        }
    }
}
