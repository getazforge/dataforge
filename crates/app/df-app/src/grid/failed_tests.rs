//! The row a refused submit stopped at.

use gpui_kit::TestAppContext;

use super::row_tests::{add_row, open, page};
use super::tests::{click, label, sent, shown};
use crate::backend::{BrowseCommand, Changed, Failure, Place, Submitted};

#[gpui_kit::test]
fn the_row_a_submit_stopped_at_is_marked_until_the_changes_are_others(cx: &mut TestAppContext) {
    let (panel, mut commands, cx) = open(cx);
    add_row(&mut commands, cx);
    for place in [Place::Held(1), Place::New(0)] {
        click("submit-changes", cx);
        assert!(!shown("failed-row", cx));
        let BrowseCommand::Submit(_, reply) = sent(&mut commands) else {
            panic!("expected a submit");
        };
        let refused = Submitted::Refused(Failure {
            message: "violates check constraint".into(),
            row: Some(place),
        });
        reply.send(Ok(refused)).expect("waits");

        let refused = Some("violates check constraint");
        assert_eq!(label("failed-row", cx).as_deref(), refused);
        assert_eq!(label("grid-status", cx).as_deref(), refused);
        assert_eq!(label("grid-pending", cx).as_deref(), Some("1 pending"));
        let marked = panel.read_with(cx, |panel, cx| {
            let delegate = panel.table.read(cx).delegate();
            (0..3)
                .filter(|&row| delegate.failure_of(row).is_some())
                .collect::<Vec<_>>()
        });
        assert_eq!(marked, [if place == Place::New(0) { 2 } else { 1 }]);
    }

    click("add-row", cx);
    let BrowseCommand::Stage(_, reply) = sent(&mut commands) else {
        panic!("expected a new row");
    };
    let two = page(2, &[], vec![Vec::new(), Vec::new()]);
    reply.send(Ok(Changed::Done(two))).expect("waits");
    assert!(!shown("failed-row", cx));
}
