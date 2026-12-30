//! Whether an AI assistant may use a data source.

use df_core::connection::AiAccess;
use gpui_kit::TestAppContext;

use super::{click, open, save, store};
use crate::data_sources::choices::Section;
use crate::workspace::tests::Folder;

#[gpui_kit::test]
fn ai_access_is_off_until_chosen_and_applied(cx: &mut TestAppContext) {
    let folder = Folder::new("ai-access");
    save(&folder, &["a"]);
    let (_workspace, cx) = open(&folder, cx);
    let kept = || store(&folder).load("a").expect("it loads").ai_access;

    click(Section::Options.id(), cx);
    click(("source-ai-access", 1_usize), cx);
    assert_eq!(kept(), AiAccess::Off);
    click("source-apply", cx);
    assert_eq!(kept(), AiAccess::ReadOnly);

    click(("source-ai-access", 0_usize), cx);
    click("source-apply", cx);
    assert_eq!(kept(), AiAccess::Off);
}
