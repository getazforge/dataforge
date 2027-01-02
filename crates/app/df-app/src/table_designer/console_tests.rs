//! The designer's script, opened in a console.

use gpui_kit::TestAppContext;

use super::edit_tests::open;
use super::tests::{designers, press_node, script, sent_nothing_to_run};
use crate::explorer::tests::press;

#[gpui_kit::test]
fn the_script_of_a_change_opens_in_a_console_and_nothing_runs(cx: &mut TestAppContext) {
    let (workspace, mut commands, cx) = open(cx);
    let console_text = |cx: &mut TestAppContext| {
        workspace.read_with(cx, |workspace, cx| {
            let console = workspace.editors().read(cx).active_console()?;
            Some(console.read(cx).editor().read(cx).value().to_string())
        })
    };
    // Nothing changed, nothing to open: the console already there stays in front.
    let before = console_text(cx);
    press("designer-open", cx);
    assert_eq!(console_text(cx), before);

    // The note's column is made not null.
    press_node(3, cx);
    press("designer-not-null", cx);
    let shown = script(cx);
    press("designer-open", cx);

    assert_eq!(console_text(cx), Some(shown));
    assert!(sent_nothing_to_run(&mut commands));
    assert_eq!(designers(&workspace, cx).len(), 1, "the designer stays");
}
