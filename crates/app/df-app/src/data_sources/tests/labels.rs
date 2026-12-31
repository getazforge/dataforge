//! The colour and the environment of a data source.

use df_core::connection::{Environment, SourceColor, SourceLabel};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{
    click, close, label, main_window, open, panel, save, sources_open, sources_window, store,
};
use crate::data_sources::choices::Section;
use crate::source_label;
use crate::workspace::tests::Folder;

/// Among the swatches, after None and Red.
const YELLOW: (&str, usize) = ("source-color", 2);
const STAGING: (&str, usize) = ("source-environment", 2);
const LABEL: SourceLabel = SourceLabel {
    color: Some(SourceColor::Yellow),
    environment: Some(Environment::Staging),
    no_history: false,
};

fn dot(cx: &mut VisualTestContext) -> Option<String> {
    label(("data-source-color", 0_usize), cx)
}

#[gpui_kit::test]
fn a_color_and_an_environment_are_applied_and_still_there_when_reopened(cx: &mut TestAppContext) {
    let folder = Folder::new("labels-apply");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    assert_eq!(dot(cx), None);

    click(YELLOW, cx);
    assert_eq!(dot(cx).as_deref(), Some("Yellow"), "before it is applied");
    click(Section::Options.id(), cx);
    click(STAGING, cx);
    let saved = store(&folder).label("a").expect("it loads");
    assert_eq!(saved, SourceLabel::default());
    click("source-apply", cx);

    assert_eq!(store(&folder).label("a").expect("it loads"), LABEL);
    assert_eq!(cx.update(|_, cx| source_label::of("a", cx)), LABEL);

    // Nothing is unsaved, so it closes without asking.
    let main = main_window(cx);
    close(cx);
    assert!(!sources_open(main));
    click("open-data-sources", main);
    let cx = sources_window(main);
    assert_eq!(dot(cx).as_deref(), Some("Yellow"));
    let shown = panel(&workspace, cx).read_with(cx, |panel, _| panel.shown_label());
    assert_eq!(shown, LABEL);

    click(("source-color", 0_usize), cx);
    click(Section::Options.id(), cx);
    click(("source-environment", 0_usize), cx);
    click("source-ok", cx);
    let saved = store(&folder).label("a").expect("it loads");
    assert_eq!(saved, SourceLabel::default());
}

#[gpui_kit::test]
fn the_query_history_can_be_turned_off(cx: &mut TestAppContext) {
    let folder = Folder::new("labels-history");
    save(&folder, &["a"]);
    let (_, cx) = open(&folder, cx);
    click(Section::Options.id(), cx);
    click("source-history", cx);
    click("source-apply", cx);

    assert!(store(&folder).label("a").expect("it loads").no_history);
    assert!(cx.update(|_, cx| source_label::of("a", cx)).no_history);
}

#[gpui_kit::test]
fn revert_restores_the_saved_label(cx: &mut TestAppContext) {
    let folder = Folder::new("labels-revert");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    click(YELLOW, cx);
    click(Section::Options.id(), cx);
    click(STAGING, cx);
    click("source-apply", cx);

    click(("source-color", 1_usize), cx);
    click(("source-environment", 3_usize), cx);
    assert_eq!(dot(cx).as_deref(), Some("Red"));
    click("source-revert", cx);

    assert_eq!(dot(cx).as_deref(), Some("Yellow"));
    panel(&workspace, cx).read_with(cx, |panel, _| {
        assert_eq!(panel.shown_label(), LABEL);
        assert!(!panel.has_unsaved_changes());
    });
}
