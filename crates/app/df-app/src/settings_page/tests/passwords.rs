use std::sync::Arc;

use df_core::connection::{
    KeptSecret, PasswordStorage, ProfileStore, SavedProfile, SecretKind, SshTunnel,
};
use df_core::{SshAuth, SshConfig};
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

/// Has `shop` go through a bastion whose key file has a passphrase, kept in the keychain.
fn add_passphrase(folder: &Folder, keychain: &MemoryStore, store: &ProfileStore) -> SecretRef {
    let reference = SecretRef::new("shop-ssh");
    keychain
        .set(&reference, Secret::new("passphrase".into()))
        .expect("the store takes it");
    let mut source = store.load("shop").expect("the source loads");
    source.profile.ssh = Some(SshTunnel {
        server: SshConfig {
            host: "bastion".into(),
            port: 22,
            user: "ops".into(),
            auth: SshAuth::KeyFile("keys/id_rsa".into()),
            known_hosts: folder.0.join("known_hosts"),
        },
        secret: Some(KeptSecret {
            reference: reference.clone(),
            storage: PasswordStorage::Keychain,
        }),
    });
    store.save(&source, None).expect("the source is saved");
    reference
}

fn passphrase_storage(saved: &SavedProfile) -> PasswordStorage {
    let kept = saved.secret(SecretKind::SshPassphrase);
    kept.expect("it uses a passphrase").storage
}

/// Whether the page has a row at `position`.
fn has_row(position: usize, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(("password-never", position)).is_some()
    })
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
        .set_storage("shop", SecretKind::Password, PasswordStorage::Never, None)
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

#[gpui_kit::test]
fn a_source_without_a_tunnel_has_no_ssh_row(cx: &mut TestAppContext) {
    let (folder, keychain, _, _) = with_source("settings-password-no-ssh");
    let (_workspace, _, mut cx) = open_passwords(&folder, &keychain, cx);

    assert!(has_row(0, &mut cx));
    assert!(!has_row(1, &mut cx));
}

#[gpui_kit::test]
fn a_kept_passphrase_has_its_row_and_goes_without_the_password(cx: &mut TestAppContext) {
    let (folder, keychain, store, password) = with_source("settings-passphrase-removed");
    let passphrase = add_passphrase(&folder, &keychain, &store);
    let (_workspace, _, mut cx) = open_passwords(&folder, &keychain, cx);
    let cx = &mut cx;
    let kept = |of| keychain.get(of).expect("the store answers").is_some();
    assert!(has_row(1, cx));
    assert!(!has_row(2, cx));

    click(("password-never", 1_usize), cx);
    assert!(kept(&passphrase), "it asks first");
    click("layout-submit", cx);

    assert!(!kept(&passphrase));
    assert!(kept(&password));
    let saved = store.load("shop").expect("the source loads");
    assert_eq!(passphrase_storage(&saved), PasswordStorage::Never);
    assert_eq!(saved.storage, PasswordStorage::Keychain);
}

#[gpui_kit::test]
fn the_open_data_sources_window_does_not_store_the_passphrase_again(cx: &mut TestAppContext) {
    let (folder, keychain, store, _) = with_source("settings-passphrase-tab");
    add_passphrase(&folder, &keychain, &store);
    let (_workspace, mut cx, mut settings) = open_passwords(&folder, &keychain, cx);
    let cx = &mut cx;
    click("open-data-sources", cx);
    let cx = sources_window(cx);
    click(("password-never", 1_usize), &mut settings);
    click("layout-submit", &mut settings);

    click("source-section-options", cx);
    click("source-read-only", cx);
    click("source-apply", cx);

    let saved = store.load("shop").expect("the source loads");
    assert!(saved.profile.config.read_only);
    assert_eq!(passphrase_storage(&saved), PasswordStorage::Never);
}
