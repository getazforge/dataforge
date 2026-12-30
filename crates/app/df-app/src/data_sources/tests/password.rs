use std::sync::Arc;

use df_core::connection::PasswordStorage;
use forge_secrets::{MemoryStore, Secret, SecretError, SecretRef, SecretStore};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{add, click, fill, form, label, listed, names_on_disk, open_on, panel, shows, store};
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

/// The password `secrets` holds under the reference of the data source saved as `name`.
fn kept(folder: &Folder, secrets: &MemoryStore, name: &str) -> Option<String> {
    let saved = store(folder).load(name).expect("the profile loads");
    let reference = saved.profile.password?;
    let secret = secrets.get(&reference).expect("the store answers");
    secret.map(|secret| secret.to_string())
}

#[gpui_kit::test]
fn an_applied_password_goes_to_the_secret_store_alone(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-password");
    let secrets = Arc::new(MemoryStore::default());
    let (workspace, cx) = open_on(&folder, secrets.clone(), cx);
    add("postg", cx);

    fill(Field::Password, "hunter2", cx);
    // Masked, so what is selected does not reach the clipboard.
    cx.simulate_keystrokes("secondary-a secondary-c");
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), None);
    click("source-apply", cx);

    assert_eq!(
        kept(&folder, &secrets, "PostgreSQL").as_deref(),
        Some("hunter2")
    );
    let profiles = std::fs::read_dir(folder.0.join("profiles")).expect("profiles are written");
    for file in profiles {
        let path = file.expect("the folder lists").path();
        let text = std::fs::read_to_string(path).expect("the profile reads");
        assert!(!text.contains("hunter2"), "{text}");
    }
    assert_eq!(form(&workspace, cx)[Field::Password as usize], "");
}

#[gpui_kit::test]
fn a_saved_password_is_never_shown_and_an_empty_field_keeps_it(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-password-kept");
    let secrets = Arc::new(MemoryStore::default());
    let (workspace, cx) = open_on(&folder, secrets.clone(), cx);
    add("postg", cx);
    fill(Field::Password, "hunter2", cx);
    click("source-apply", cx);
    add("mysql", cx);
    assert_eq!(form(&workspace, cx)[Field::Password as usize], "");
    click("source-apply", cx);

    assert_eq!(listed(cx), ["PostgreSQL", "MySQL"]);
    click(("data-source", 0_usize), cx);
    assert_eq!(form(&workspace, cx)[Field::Password as usize], "");
    // Typed and taken back: nothing to write, and the saved one stays.
    fill(Field::Password, "typo", cx);
    fill(Field::Password, "", cx);
    assert!(!workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let panel = editors.data_sources().expect("the tab is open").read(cx);
        panel.has_unsaved_changes()
    }));
    fill(Field::Host, "other", cx);
    click("source-apply", cx);
    assert_eq!(
        kept(&folder, &secrets, "PostgreSQL").as_deref(),
        Some("hunter2")
    );
    assert_eq!(kept(&folder, &secrets, "MySQL"), None);
}

#[gpui_kit::test]
fn a_sqlite_data_source_takes_no_password(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-password-sqlite");
    let (_, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);

    add("sqlite", cx);
    assert!(!shows(Field::Password.id(), cx));
    click("source-apply", cx);
    add("postg", cx);
    assert!(shows(Field::Password.id(), cx));
}

/// A keychain that cannot be written.
#[derive(Debug)]
struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &SecretRef) -> Result<Option<Secret>, SecretError> {
        Ok(None)
    }

    fn set(&self, _: &SecretRef, _: Secret) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }

    fn delete(&self, _: &SecretRef) -> Result<(), SecretError> {
        Ok(())
    }
}

#[gpui_kit::test]
fn a_password_that_cannot_be_kept_says_why_and_stays_unsaved(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-password-locked");
    let (workspace, cx) = open_on(&folder, Arc::new(Locked), cx);
    add("postg", cx);
    fill(Field::Password, "hunter2", cx);

    click("source-apply", cx);

    assert_eq!(
        label("source-error", cx).as_deref(),
        Some("the secret store is unavailable: locked")
    );
    assert_eq!(names_on_disk(&folder), [""; 0]);
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert_eq!(form(&workspace, cx)[Field::Password as usize], "hunter2");
    workspace.read_with(cx, |workspace, cx| {
        let editors = workspace.editors().read(cx);
        let panel = editors.data_sources().expect("the tab is open").read(cx);
        assert!(panel.has_unsaved_changes());
    });
}

#[gpui_kit::test]
fn ok_closes_the_tab_before_the_keychain_answers(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-ok-slow");
    let (_, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    add("postg", cx);
    fill(Field::Password, "hunter2", cx);

    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("source-ok", cx);
    });
    let closed = cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("data-sources").is_none()
    });
    assert!(closed);
    // What writes to the keychain has not run yet.
    assert_eq!(names_on_disk(&folder), [""; 0]);
    cx.run_until_parked();
    assert_eq!(names_on_disk(&folder), ["PostgreSQL"]);
    assert!(!shows("data-sources", cx));
}

#[gpui_kit::test]
fn an_ok_that_fails_brings_the_tab_back_with_what_was_typed(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-ok-locked");
    let (workspace, cx) = open_on(&folder, Arc::new(Locked), cx);
    add("postg", cx);
    fill(Field::Password, "hunter2", cx);

    click("source-ok", cx);

    assert_eq!(
        label("source-error", cx).as_deref(),
        Some("the secret store is unavailable: locked")
    );
    assert_eq!(form(&workspace, cx)[Field::Password as usize], "hunter2");
}

#[gpui_kit::test]
fn a_window_closed_after_ok_waits_for_the_changes(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-ok-close");
    let (_, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    add("postg", cx);

    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("source-ok", cx);
    });
    assert!(!cx.simulate_close());
    cx.run_until_parked();

    assert_eq!(names_on_disk(&folder), ["PostgreSQL"]);
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn how_the_password_is_kept_is_chosen_beside_it(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-password-storage");
    let secrets = Arc::new(MemoryStore::default());
    let (workspace, cx) = open_on(&folder, secrets.clone(), cx);
    let panel = panel(&workspace, cx);
    let choose = |name: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| panel.choose_storage(name, window, cx));
        });
    };
    add("postg", cx);
    fill(Field::Password, "hunter2", cx);
    choose("Never", cx);
    click("source-apply", cx);
    let saved = store(&folder).load("PostgreSQL").expect("it loads");
    assert_eq!(saved.storage, PasswordStorage::Never);
    assert!(saved.profile.password.is_some(), "each connection asks");
    assert_eq!(kept(&folder, &secrets, "PostgreSQL"), None);

    // To keep it, it has to be given again.
    choose("Forever", cx);
    assert!(shows("source-password-error", cx));
    click("source-apply", cx);
    let saved = store(&folder).load("PostgreSQL").expect("it loads");
    assert_eq!(saved.storage, PasswordStorage::Never);
    fill(Field::Password, "again", cx);
    assert!(!shows("source-password-error", cx));
    click("source-apply", cx);
    assert_eq!(
        kept(&folder, &secrets, "PostgreSQL").as_deref(),
        Some("again")
    );
}
