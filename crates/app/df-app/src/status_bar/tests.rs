use df_sql::Dialect;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualContext, VisualTestContext};

use crate::backend::Sources;
use crate::console::ConsolePanel;
use crate::workspace::Workspace;
use crate::workspace::tests::{click, open, open_with, write};

fn console(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ConsolePanel> {
    workspace.read_with(cx, |workspace, cx| {
        let console = workspace.editors().read(cx).active_console();
        console.expect("a console is open").clone()
    })
}

fn shows_dialect(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("dialect").is_some()
    })
}

/// Chooses the dialect `position` places down the menu.
fn choose(position: usize, cx: &mut VisualTestContext) {
    click("dialect", cx);
    cx.simulate_keystrokes(&["down"; 4][..position].join(" "));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_text_without_a_data_source_is_read_in_the_dialect_chosen(cx: &mut TestAppContext) {
    let (workspace, cx) = open_with(Sources::unserved(None), cx);
    let console = console(&workspace, cx);
    let dialect = |cx: &mut VisualTestContext| console.read_with(cx, |c, _| c.dialect());
    assert!(shows_dialect(cx));
    assert_eq!(dialect(cx), Some(Dialect::Postgres));

    // What is a comment to one is an operator to the other.
    const TEXT: &str = "SELECT 1 # FROM  t";
    let reformatted = |cx: &mut VisualTestContext| {
        write(&workspace, TEXT, cx);
        let editor = console.read_with(cx, |console, _| console.editor().clone());
        cx.focus(&editor);
        cx.simulate_keystrokes("secondary-alt-l");
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| editor.value().to_string())
    };
    assert_eq!(reformatted(cx), "select 1 #\nfrom t");
    choose(2, cx);
    assert_eq!(dialect(cx), Some(Dialect::MySql));
    assert_eq!(reformatted(cx), "select 1 # FROM  t");

    let saved = workspace.read_with(cx, |workspace, cx| {
        workspace.editors().read(cx).open_tabs(cx)
    });
    assert_eq!(saved[0].dialect, Some(Dialect::MySql));
    choose(1, cx);
    let first = cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.editors().clone().update(cx, |editors, cx| {
                editors.open_saved(Some(saved), window, cx);
                editors.active_console().cloned()
            })
        })
    });
    let first = first.expect("the saved tab is open");
    assert_eq!(
        first.read_with(cx, |c, _| c.dialect()),
        Some(Dialect::MySql)
    );
    assert_eq!(dialect(cx), Some(Dialect::Postgres));
}

#[gpui_kit::test]
fn a_data_source_says_the_dialect_itself(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert!(!shows_dialect(cx));
    let console = console(&workspace, cx);
    // As when its source is saved again after it was removed.
    console.update(cx, |console, cx| console.choose_dialect(Dialect::MySql, cx));
    assert_eq!(
        console.read_with(cx, |c, _| c.dialect()),
        Some(Dialect::Postgres)
    );
}
