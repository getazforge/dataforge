use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileStore};
use df_driver_api::Engine;
use forge_secrets::{MemoryStore, Secret, SecretRef, SecretStore};
use gpui_kit::TestAppContext;

use super::*;
use crate::backend::profile_store;
use crate::backend::tests::profile;
use crate::data_sources::tests::sources_window;

/// A folder with the data source `shop`, whose password is in the keychain given.
fn with_source(test: &str) -> (Folder, Arc<MemoryStore>, ProfileStore, SecretRef) {
    let folder = Folder::new(test);
    let keychain = Arc::new(MemoryStore::default());
    let store = profile_store(&folder.0, keychain.clone());
    let source = profile("shop", Engine::Postgres, 1, PasswordStorage::Keychain);
    let reference = source.profile.password.clone().expect("it uses a password");
    store
        .save(&source, Some(Secret::new("stored".into())))
        .expect("the source is saved");
    (folder, keychain, store, reference)
}

/// The main window and the settings one, on that page.
fn open_passwords(
    folder: &Folder,
    keychain: &Arc<MemoryStore>,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, VisualTestContext, VisualTestContext) {
    let (workspace, mut cx) = open(folder, cx);
    workspace.update(&mut cx, |workspace, cx| {
        let keychain = keychain.clone();
        workspace
            .sources()
            .update(cx, |sources, _| sources.set_store(&folder.0, keychain));
    });
    let mut settings = open_settings(&mut cx);
    show_page("Passwords", &mut settings);
    (workspace, cx, settings)
}

#[gpui_kit::test]
fn a_stored_password_is_removed_only_once_confirmed(cx: &mut TestAppContext) {
    let (folder, keychain, store, reference) = with_source("settings-password-removed");
    let (_workspace, _, mut cx) = open_passwords(&folder, &keychain, cx);
    let cx = &mut cx;
    let kept = || keychain.get(&reference).expect("the store answers");
    let storage = || store.load("shop").expect("the source loads").storage;

    click(("password-never", 0_usize), cx);
    assert!(kept().is_some());
    click("layout-cancel", cx);
    assert!(kept().is_some());
    assert_eq!(storage(), PasswordStorage::Keychain);

    click(("password-never", 0_usize), cx);
    click("layout-submit", cx);
    assert_eq!(kept(), None);
    assert_eq!(storage(), PasswordStorage::Never);
    assert!(!shows("layout-submit", cx));
}

#[gpui_kit::test]
fn storing_again_asks_for_the_password(cx: &mut TestAppContext) {
    let (folder, keychain, store, reference) = with_source("settings-password-stored");
    store
        .set_storage("shop", PasswordStorage::Never, None)
        .expect("the source is saved");
    let (_workspace, _, mut cx) = open_passwords(&folder, &keychain, cx);
    let cx = &mut cx;

    click(("password-keychain", 0_usize), cx);
    cx.update(|window, cx| window.input("typed", cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let kept = keychain.get(&reference).expect("the store answers");
    assert_eq!(kept.map(|kept| kept.to_string()).as_deref(), Some("typed"));
    let saved = store.load("shop").expect("the source loads");
    assert_eq!(saved.storage, PasswordStorage::Keychain);
}

#[gpui_kit::test]
fn the_open_data_sources_window_does_not_undo_the_choice(cx: &mut TestAppContext) {
    let (folder, keychain, store, _) = with_source("settings-password-tab");
    let (_workspace, mut cx, mut settings) = open_passwords(&folder, &keychain, cx);
    let cx = &mut cx;
    click("open-data-sources", cx);
    let cx = sources_window(cx);
    click(("password-never", 0_usize), &mut settings);
    click("layout-submit", &mut settings);

    click("source-section-options", cx);
    click("source-read-only", cx);
    click("source-apply", cx);

    let saved = store.load("shop").expect("the source loads");
    assert!(saved.profile.config.read_only);
    assert_eq!(saved.storage, PasswordStorage::Never);
}
