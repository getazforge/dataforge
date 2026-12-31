use df_core::CsvFormat;
use gpui_kit::TestAppContext;

use super::*;

fn names(folder: &Folder) -> Vec<String> {
    let formats = saved(folder).csv_formats;
    formats.into_iter().map(|format| format.name).collect()
}

#[gpui_kit::test]
fn a_format_is_added_described_and_removed(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-csv");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let cx = &mut open_settings(cx);
    show_page("CSV formats", cx);

    click("csv-add", cx);
    for (field, text) in [
        ("csv-name", "Mine"),
        ("csv-separator", "\\t"),
        ("csv-quote", "'"),
        ("csv-null", "NULL"),
    ] {
        type_into(field, text, cx);
        assert!(!shows("settings-error", cx), "{field}");
    }
    click("csv-header", cx);

    let mine = CsvFormat {
        name: "Mine".into(),
        separator: '\t',
        quote: '\'',
        header: false,
        null_text: "NULL".into(),
    };
    assert_eq!(saved(&folder).csv_formats.last(), Some(&mine));
    assert_eq!(
        names(&folder),
        ["Semicolon-separated", "Pipe-separated", "Mine"]
    );

    click(("csv-format", 0_usize), cx);
    click("csv-remove", cx);
    assert_eq!(names(&folder), ["Pipe-separated", "Mine"]);

    click("reset-csv_formats", cx);
    assert_eq!(saved(&folder), Settings::default());
}

#[gpui_kit::test]
fn what_a_format_cannot_be_is_said_and_not_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("settings-csv-refused");
    let (_, mut cx) = open(&folder, cx);
    let cx = &mut cx;
    let cx = &mut open_settings(cx);
    show_page("CSV formats", cx);

    for (field, text) in [
        ("csv-name", "tsv"),
        ("csv-separator", "ab"),
        ("csv-separator", "\""),
        ("csv-null", "a;b"),
    ] {
        type_into(field, text, cx);
        assert!(shows("settings-error", cx), "{field}: {text}");
        // Leaving the field brings back what is saved.
        click("settings-search", cx);
        assert!(!shows("settings-error", cx), "{field}: {text}");
    }
    let first = saved(&folder).csv_formats.remove(0);
    assert_eq!((first.separator, first.quote), (';', '"'));
}
