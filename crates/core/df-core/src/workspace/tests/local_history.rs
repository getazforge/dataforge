use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use super::Folder;
use crate::workspace::{DiffLine, LocalHistory, REVISIONS_PER_CONSOLE, Revision};

fn revision(text: &str, seconds: u64, label: Option<&str>) -> Revision {
    Revision {
        text: text.to_owned(),
        recorded_at: UNIX_EPOCH + Duration::new(1_700_000_000 + seconds, 123_456_789),
        label: label.map(str::to_owned),
    }
}

fn recorded(texts: &[&str]) -> LocalHistory {
    let mut history = LocalHistory::default();
    for (seconds, text) in (0..).zip(texts) {
        history.record(revision(text, seconds, None));
    }
    history
}

fn texts(history: &LocalHistory) -> Vec<&str> {
    history.revisions().iter().map(|r| &*r.text).collect()
}

#[test]
fn a_text_equal_to_the_latest_is_not_recorded() {
    let mut history = recorded(&["select 1"]);

    assert!(!history.record(revision("select 1", 9, Some("Reformat"))));
    assert_eq!(history.revisions(), [revision("select 1", 0, None)]);

    assert!(history.record(revision("select 2", 10, None)));
    // Equal to an earlier one, not to the latest: it is a change.
    assert!(history.record(revision("select 1", 11, None)));
    assert_eq!(texts(&history), ["select 1", "select 2", "select 1"]);
}

#[test]
fn only_the_newest_revisions_are_kept() {
    let all: Vec<String> = (0..REVISIONS_PER_CONSOLE + 2)
        .map(|i| format!("select {i}"))
        .collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();

    let history = recorded(&all);

    assert_eq!(texts(&history), all[2..]);
}

/// The diff as one line per entry, marked as in a unified diff.
fn diff(old: &str, new: &str) -> Vec<String> {
    let history = recorded(&[old]);
    let lines = history.diff(0, new).unwrap();
    lines
        .into_iter()
        .map(|line| match line {
            DiffLine::Unchanged(text) => format!(" {text}"),
            DiffLine::Removed(text) => format!("-{text}"),
            DiffLine::Added(text) => format!("+{text}"),
        })
        .collect()
}

#[test]
fn the_diff_shows_added_removed_and_changed_lines_wherever_they_are() {
    let cases: &[(&str, &str, &[&str])] = &[
        ("a\nb", "x\na\nb", &["+x", " a", " b"]),
        ("a\nb", "a\nx\nb", &[" a", "+x", " b"]),
        ("a\nb", "a\nb\nx", &[" a", " b", "+x"]),
        ("x\na\nb", "a\nb", &["-x", " a", " b"]),
        ("a\nx\nb", "a\nb", &[" a", "-x", " b"]),
        ("a\nb\nx", "a\nb", &[" a", " b", "-x"]),
        ("a\nb\nc", "x\nb\nc", &["-a", "+x", " b", " c"]),
        ("a\nb\nc", "a\nx\nc", &[" a", "-b", "+x", " c"]),
        ("a\nb\nc", "a\nb\nx", &[" a", " b", "-c", "+x"]),
        (
            "a\nb\nc\nd\ne",
            "b\nc\nx\ne\nf",
            &["-a", " b", " c", "-d", "+x", " e", "+f"],
        ),
        ("a\na", "a\na\na", &[" a", " a", "+a"]),
        ("a", "a\n", &[" a", "+"]),
        ("", "a", &["+a"]),
        ("a", "", &["-a"]),
        ("a\nb", "a\nb", &[" a", " b"]),
    ];
    for (old, new, expected) in cases {
        assert_eq!(diff(old, new), *expected, "{old:?} to {new:?}");
    }
}

#[test]
fn reverting_gives_the_text_of_the_revision() {
    let history = recorded(&["select 1;", "select 1;\nselect 2;"]);

    assert_eq!(history.revert_text(0), Some("select 1;"));
    assert_eq!(history.revert_text(1), Some("select 1;\nselect 2;"));
    assert_eq!(history.revert_text(2), None);
    assert_eq!(history.diff(2, ""), None);
}

#[test]
fn each_console_comes_back_with_its_order_times_and_labels() {
    let folder = Folder::new("local-history");
    let mut first = LocalHistory::default();
    first.record(revision("select 1", 5, None));
    first.record(revision("select año 🦀\r\n", 3, Some("Rename")));
    let second = recorded(&["select 2"]);

    folder
        .open()
        .save_local_history("shop", "console", &first)
        .unwrap();
    folder
        .open()
        .save_local_history("shop", "console_2", &second)
        .unwrap();
    folder.open().save("shop", &[]).unwrap();

    let load = |console| folder.open().load_local_history("shop", console).unwrap();
    assert_eq!(load("console"), first);
    assert_eq!(load("console_2"), second);
    assert_eq!(load("console_3"), LocalHistory::default());
}

#[test]
fn a_file_from_before_the_local_history_keeps_its_tabs_and_has_none() {
    let folder = Folder::new("no-local-history");
    fs::create_dir_all(folder.0.join("projects")).unwrap();
    fs::write(
        folder.0.join("projects/shop.json"),
        r#"{"tabs": [{"data_source": "pg-a", "text": "select 1", "line": 1, "column": 1}], "history": [], "docks": null}"#,
    )
    .unwrap();
    let store = folder.open();

    assert_eq!(
        store.load_local_history("shop", "console").unwrap(),
        LocalHistory::default()
    );
    assert_eq!(store.load("shop").unwrap().len(), 1);
}
