//! How the bastion is entered, chosen and typed in the SSH section.

use std::path::Path;
use std::sync::Arc;

use df_core::connection::{PasswordStorage, SecretKind};
use df_core::{SshAuth, SshConfig};
use forge_secrets::MemoryStore;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::password::Locked;
use super::{click, fill, label, open_on, panel, save, shows, store};
use crate::data_sources::DataSourcesPanel;
use crate::data_sources::choices::Section;
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

const SECRET_ERROR: &str = "source-ssh-secret-error";

/// Picks `name` in the dropdown, as the user does.
pub(super) fn choose_auth(
    panel: &Entity<DataSourcesPanel>,
    name: &'static str,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.ssh_auth.update(cx, |choice, cx| {
                choice.set_selected_value(&name, window, cx);
            });
            panel.use_ssh(true, window, cx);
        });
    });
}

fn choose_storage(panel: &Entity<DataSourcesPanel>, name: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            let kind = panel.ssh_secret_kind(cx).expect("it takes a secret");
            panel.choose_storage(kind, name, window, cx);
        });
    });
}

/// What the keychain holds of the bastion's secret of `a`.
fn kept(folder: &Folder, secrets: &Arc<MemoryStore>, kind: SecretKind) -> Option<String> {
    let store = crate::backend::profile_store(&folder.0, secrets.clone());
    let saved = store.load("a").expect("it loads");
    let secret = store.secret(&saved, kind, |_| None).ok()?;
    secret.map(|secret| secret.to_string())
}

/// What the empty field of the bastion's password shows.
fn hint(panel: &Entity<DataSourcesPanel>, cx: &mut VisualTestContext) -> String {
    panel.read_with(cx, |panel, cx| {
        let input = panel.inputs.get(Field::SshPassword).read(cx);
        input.presentation().placeholder().to_string()
    })
}

fn saved_auth(folder: &Folder) -> SshAuth {
    let ssh = store(folder).load("a").expect("it loads").profile.ssh;
    ssh.expect("it has a bastion").server.auth
}

fn assert_no_file_holds(folder: &Path, secret: &str) {
    for file in std::fs::read_dir(folder.join("profiles")).expect("profiles are written") {
        let text = std::fs::read_to_string(file.expect("it lists").path());
        assert!(!text.expect("it reads").contains(secret));
    }
}

#[gpui_kit::test]
fn each_way_into_the_bastion_has_its_own_fields_and_secret(cx: &mut TestAppContext) {
    let folder = Folder::new("ssh-auth");
    save(&folder, &["a"]);
    let secrets = Arc::new(MemoryStore::default());
    let (workspace, cx) = open_on(&folder, secrets.clone(), cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssh.id(), cx);
    click("source-use-ssh", cx);
    fill(Field::SshHost, "bastion", cx);
    fill(Field::SshUser, "ops", cx);

    fill(Field::SshKey, "/keys/id_rsa", cx);
    assert!(!shows(Field::SshPassword.id(), cx));
    assert!(!shows(SECRET_ERROR, cx), "a key may have no passphrase");
    fill(Field::SshPassphrase, "hunter2", cx);
    click("source-apply", cx);
    assert_eq!(saved_auth(&folder), SshAuth::KeyFile("/keys/id_rsa".into()));
    let passphrase = || kept(&folder, &secrets, SecretKind::SshPassphrase);
    assert_eq!(passphrase().as_deref(), Some("hunter2"));
    assert_no_file_holds(&folder.0, "hunter2");

    choose_auth(&panel, "Password", cx);
    assert!(!shows(Field::SshKey.id(), cx));
    assert!(!shows(Field::SshPassphrase.id(), cx));
    let missing = label(SECRET_ERROR, cx);
    assert_eq!(missing.as_deref(), Some("Password required"));
    assert!(!panel.read_with(cx, |panel, _| panel.can_apply()));
    assert_eq!(hint(&panel, cx), "", "none is kept yet");
    fill(Field::SshPassword, "swordfish", cx);
    let request = panel.read_with(cx, |panel, _| {
        panel.request(panel.selected.expect("one is shown"))
    });
    let typed = request.expect("it can be tested").typed;
    let typed = typed.get(&SecretKind::SshPassword).expect("it was typed");
    assert_eq!(typed.as_str(), "swordfish");
    click("source-apply", cx);
    assert_eq!(saved_auth(&folder), SshAuth::Password);
    let password = || kept(&folder, &secrets, SecretKind::SshPassword);
    assert_eq!(password().as_deref(), Some("swordfish"));
    assert_eq!(passphrase(), None);
    assert_no_file_holds(&folder.0, "swordfish");
    let shown = panel.read_with(cx, |panel, cx| panel.inputs.text(Field::SshPassword, cx));
    assert_eq!(shown, "");
    assert_ne!(hint(&panel, cx), "", "one is kept");

    choose_auth(&panel, "SSH agent", cx);
    for field in [Field::SshKey, Field::SshPassphrase, Field::SshPassword] {
        assert!(!shows(field.id(), cx), "{field:?}");
    }
    assert!(!shows("source-ssh-storage", cx));
    assert!(!shows(SECRET_ERROR, cx));
    click("source-apply", cx);
    assert_eq!(saved_auth(&folder), SshAuth::Agent);
    assert_eq!(password(), None);

    // Off and on again, before it is applied, is no change.
    click("source-use-ssh", cx);
    click("source-use-ssh", cx);
    assert!(!panel.read_with(cx, |panel, _| panel.has_unsaved_changes()));
}

#[gpui_kit::test]
fn how_the_ssh_password_is_kept_is_chosen_beside_it(cx: &mut TestAppContext) {
    let folder = Folder::new("ssh-storage");
    save(&folder, &["a"]);
    let secrets = Arc::new(MemoryStore::default());
    let (workspace, cx) = open_on(&folder, secrets.clone(), cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssh.id(), cx);
    click("source-use-ssh", cx);
    choose_auth(&panel, "Password", cx);
    choose_storage(&panel, "This session", cx);
    assert!(!shows(SECRET_ERROR, cx), "it is asked for");
    click("source-apply", cx);

    let saved = store(&folder).load("a").expect("it loads");
    let secret = saved.secret(SecretKind::SshPassword).expect("it uses one");
    assert_eq!(secret.storage, PasswordStorage::Session);
    // The database's password is kept as it was.
    assert_eq!(saved.storage, PasswordStorage::Never);
    let shown = panel.read_with(cx, |panel, cx| {
        panel.ssh_storage.read(cx).selected_value().copied()
    });
    assert_eq!(shown, Some("This session"));
}

#[gpui_kit::test]
fn an_ssh_password_that_cannot_be_kept_says_why_and_stays_typed(cx: &mut TestAppContext) {
    let folder = Folder::new("ssh-locked");
    save(&folder, &["a"]);
    let (workspace, cx) = open_on(&folder, Arc::new(Locked), cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssh.id(), cx);
    click("source-use-ssh", cx);
    choose_auth(&panel, "Password", cx);
    fill(Field::SshPassword, "swordfish", cx);

    click("source-apply", cx);

    let error = label("source-error", cx);
    let locked = "the secret store is unavailable: locked";
    assert_eq!(error.as_deref(), Some(locked));
    let shown = panel.read_with(cx, |panel, cx| panel.inputs.text(Field::SshPassword, cx));
    assert_eq!(shown, "swordfish");
    assert_eq!(
        store(&folder).load("a").expect("it loads").profile.ssh,
        None
    );
}

#[gpui_kit::test]
fn another_way_into_the_bastion_keeps_its_known_hosts(cx: &mut TestAppContext) {
    let folder = Folder::new("ssh-known-hosts");
    save(&folder, &["a"]);
    let mut saved = store(&folder).load("a").expect("it loads");
    let server = SshConfig {
        host: "bastion".into(),
        port: 22,
        user: "ops".into(),
        auth: SshAuth::KeyFile("/keys/id_rsa".into()),
        known_hosts: "/keys/known_hosts".into(),
    };
    saved.profile.ssh = Some(server.clone().into());
    store(&folder).save(&saved, None).expect("it saves");
    let (workspace, cx) = open_on(&folder, Arc::new(MemoryStore::default()), cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssh.id(), cx);
    choose_auth(&panel, "Password", cx);
    fill(Field::SshPassword, "swordfish", cx);
    click("source-apply", cx);

    let ssh = store(&folder).load("a").expect("it loads").profile.ssh;
    let expected = SshConfig {
        auth: SshAuth::Password,
        ..server
    };
    assert_eq!(ssh.expect("it has a bastion").server, expected);
}
