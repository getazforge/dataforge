//! The colour and the environment of a data source.

use std::cell::Cell;
use std::rc::Rc;

use df_core::connection::{Environment, SourceColor, SourceLabel};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{click, label, open, panel, save, shows, store};
use crate::data_sources::Applied;
use crate::source_label;
use crate::workspace::tests::Folder;

/// Among the swatches, after None and Red.
const YELLOW: (&str, usize) = ("source-color", 2);
const STAGING: (&str, usize) = ("source-environment", 2);
const LABEL: SourceLabel = SourceLabel {
    color: Some(SourceColor::Yellow),
    environment: Some(Environment::Staging),
};

fn dot(cx: &mut VisualTestContext) -> Option<String> {
    label(("data-source-color", 0_usize), cx)
}

#[gpui_kit::test]
fn a_color_and_an_environment_are_applied_and_still_there_when_reopened(cx: &mut TestAppContext) {
    let folder = Folder::new("labels-apply");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    let applied = Rc::new(Cell::new(0));
    let sources = panel(&workspace, cx);
    let count = applied.clone();
    let _applied = cx.update(|_, cx| {
        cx.subscribe(&sources, move |_, _: &Applied, _| {
            count.set(count.get() + 1);
        })
    });
    assert_eq!(dot(cx), None);

    click(YELLOW, cx);
    assert_eq!(dot(cx).as_deref(), Some("Yellow"), "before it is applied");
    click(STAGING, cx);
    let saved = store(&folder).label("a").expect("it loads");
    assert_eq!(saved, SourceLabel::default());
    click("source-apply", cx);

    assert_eq!(store(&folder).label("a").expect("it loads"), LABEL);
    assert_eq!(cx.update(|_, cx| source_label::of("a", cx)), LABEL);
    assert_eq!(applied.get(), 1);

    // Nothing is unsaved, so it closes without asking.
    click("close-data-sources", cx);
    assert!(!shows("data-sources", cx));
    click("open-data-sources", cx);
    assert_eq!(dot(cx).as_deref(), Some("Yellow"));
    let shown = panel(&workspace, cx).read_with(cx, |panel, _| panel.shown_label());
    assert_eq!(shown, LABEL);

    click(("source-color", 0_usize), cx);
    click(("source-environment", 0_usize), cx);
    click("source-ok", cx);
    let saved = store(&folder).label("a").expect("it loads");
    assert_eq!(saved, SourceLabel::default());
}

#[gpui_kit::test]
fn revert_restores_the_saved_label(cx: &mut TestAppContext) {
    let folder = Folder::new("labels-revert");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    click(YELLOW, cx);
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
