use std::fs;

use gpui_kit::TestAppContext;
use gpui_kit::component::{ActiveTheme, ThemeMode};

use super::{DARK, LIGHT, choose, init};
use crate::workspace::tests::Folder;

fn shown(cx: &mut TestAppContext) -> String {
    cx.update(|cx| cx.theme().theme_name().to_string())
}

#[gpui_kit::test]
fn starts_dark_and_then_as_it_was_last_chosen(cx: &mut TestAppContext) {
    let folder = Folder::new("theme-chosen");
    cx.update(gpui_kit::init);
    cx.update(|cx| init(Some(&folder.0), cx));
    assert_eq!(shown(cx), DARK);

    cx.update(|cx| choose(ThemeMode::Light, &folder.0, cx))
        .expect("the choice is saved");
    assert_eq!(shown(cx), LIGHT);
    cx.update(|cx| init(None, cx));
    assert_eq!(shown(cx), DARK);
    cx.update(|cx| init(Some(&folder.0), cx));
    assert_eq!(shown(cx), LIGHT);
}

#[gpui_kit::test]
fn a_choice_that_cannot_be_saved_changes_nothing(cx: &mut TestAppContext) {
    let folder = Folder::new("theme-unsaved");
    fs::create_dir_all(folder.0.join("theme")).expect("a folder takes the file's name");
    cx.update(gpui_kit::init);
    cx.update(|cx| init(Some(&folder.0), cx));

    let chosen = cx.update(|cx| choose(ThemeMode::Light, &folder.0, cx));

    assert!(chosen.is_err());
    assert_eq!(shown(cx), DARK);
}
