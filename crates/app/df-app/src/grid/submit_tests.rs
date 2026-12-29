//! Submitting to a data source marked as production.

use gpui_kit::TestAppContext;

use super::row_tests::{add_row, open};
use super::tests::{click, label, sent};
use crate::backend::BrowseCommand;
use crate::workspace::event_tests::{PRODUCTION, label_source};

#[gpui_kit::test]
fn production_is_asked_about_before_a_submit(cx: &mut TestAppContext) {
    let (_panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);
    label_source(PRODUCTION, cx);

    click("submit-changes", cx);
    assert!(commands.next().is_none());
    assert_eq!(
        label("production-statement", cx).as_deref(),
        Some("Changes to s.t")
    );
    click("production-cancel", cx);
    assert!(commands.next().is_none());

    click("submit-changes", cx);
    click("production-run", cx);
    assert!(matches!(sent(&mut commands), BrowseCommand::Submit(..)));
}
