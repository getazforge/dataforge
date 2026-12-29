//! The icons of the commands.

use df_core::commands::commands;
use gpui_kit::AssetSource;

use super::command_icon;
use crate::icons::IconAssets;

#[test]
fn every_commands_icon_is_bundled() {
    for command in commands() {
        let Some(icon) = command_icon(command) else {
            continue;
        };
        let found = IconAssets.load(&icon.path()).expect("the assets load");
        assert!(found.is_some(), "{}", command.id());
    }
}
