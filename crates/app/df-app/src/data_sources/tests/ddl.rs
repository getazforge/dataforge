//! The DDL data source: its files, and the question removing a mapped one asks.

use std::path::PathBuf;

use gpui_kit::component::WindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{click, listed, names_on_disk, open, save, shows, store};
use crate::workspace::tests::Folder;

fn asks(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn chosen_files_are_saved_and_one_can_be_removed(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-ddl-files");
    let (_, cx) = open(&folder, cx);
    click("source-add-ddl", cx);
    assert_eq!(listed(cx), ["DDL"]);
    assert!(!shows("source-host", cx), "there is no server to name");

    click("source-add-files", cx);
    cx.simulate_path_prompt_response(|_| {
        Some(vec![
            PathBuf::from("/data/a.sql"),
            PathBuf::from("/data/b.sql"),
        ])
    });
    click("source-remove-file-0", cx);
    click("source-apply", cx);

    let saved = store(&folder).load("DDL").expect("saved");
    let files = saved.profile.ddl.expect("a DDL source").files;
    assert_eq!(files, [PathBuf::from("/data/b.sql")]);
}

#[gpui_kit::test]
fn removing_a_mapped_source_asks_first(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-ddl-remove");
    save(&folder, &["live"]);
    let mut ddl = store(&folder).load("live").expect("saved");
    "ddl".clone_into(&mut ddl.profile.config.name);
    ddl.profile.password = None;
    ddl.profile.ddl = Some(df_core::DdlSource {
        files: Vec::new(),
        mappings: vec![df_core::DdlMapping {
            data_source: "live".to_owned(),
            schema: "public".to_owned(),
        }],
    });
    store(&folder).save(&ddl, None).expect("saved");
    let (_, cx) = open(&folder, cx);
    click(("data-source-item", 0_usize), cx);
    assert_eq!(listed(cx), ["ddl", "live"]);

    click("source-delete", cx);
    assert!(asks(cx));
    assert_eq!(listed(cx), ["ddl", "live"], "not before the answer");
    cx.simulate_keystrokes("enter");
    assert!(!asks(cx));
    assert_eq!(listed(cx), ["live"]);
    click("source-apply", cx);
    assert_eq!(names_on_disk(&folder), ["live"]);
}
