mod apply;
mod ssh;
mod trusted;

use df_driver_api::{Engine, SslMode};
use forge_secrets::{Secret, SecretRef, SecretStore};

use super::*;
use crate::connection::SecretKind::Password;
use crate::connection::{
    BundledDriver, Environment, Fixture, PasswordStorage, SourceColor, search_engines,
};

fn driver(name: &str) -> BundledDriver {
    search_engines(name)[0]
}

fn secret(value: &str) -> Secret {
    Secret::new(value.into())
}

/// A store holding `names`, each with the keychain password `pw-<name>`.
fn stored(fixture: &Fixture, names: &[&str]) -> ProfileStore {
    let store = fixture.open();
    let mut editor = DataSourceEditor::load(&store).unwrap();
    for name in names {
        let id = editor.create(driver("postgres"));
        editor.rename(id, name).unwrap();
        editor
            .set_secret(id, Password, secret(&format!("pw-{name}")))
            .unwrap();
    }
    editor.apply(&store).unwrap();
    store
}

fn id(editor: &DataSourceEditor, name: &str) -> SourceId {
    editor
        .sources()
        .find(|(_, saved)| saved.profile.config.name == name)
        .unwrap()
        .0
}

fn names(editor: &DataSourceEditor) -> Vec<String> {
    editor
        .sources()
        .map(|(_, saved)| saved.profile.config.name.clone())
        .collect()
}

fn changes(editor: &DataSourceEditor) -> Vec<(ChangeKind, String)> {
    editor
        .changes()
        .into_iter()
        .map(|change| (change.kind, change.name))
        .collect()
}

fn reference(saved: &SavedProfile) -> SecretRef {
    saved.profile.password.clone().unwrap()
}

/// Each saved name with the keychain password it leads to.
fn on_disk(fixture: &Fixture) -> Vec<(String, Option<String>)> {
    fixture
        .open()
        .load_all()
        .unwrap()
        .into_iter()
        .map(|saved| {
            let password = saved.profile.password.as_ref().and_then(|reference| {
                let secret = fixture.keychain.get(reference).unwrap();
                secret.map(|secret| secret.to_string())
            });
            (saved.profile.config.name, password)
        })
        .collect()
}

fn entry(name: &str, password: &str) -> (String, Option<String>) {
    (name.into(), Some(password.into()))
}

#[test]
fn loading_changes_nothing() {
    let fixture = Fixture::new("editor-load");
    let store = stored(&fixture, &["b", "a"]);
    let editor = DataSourceEditor::load(&store).unwrap();
    assert_eq!(names(&editor), ["a", "b"]);
    assert!(!editor.has_unsaved_changes());
    assert_eq!(editor.changes(), []);
}

#[test]
fn a_created_data_source_is_named_after_its_engine() {
    let fixture = Fixture::new("editor-create");
    let mut editor = DataSourceEditor::load(&fixture.open()).unwrap();
    let postgres = editor.create(driver("postgres"));
    let sqlite = editor.create(driver("sqlite"));
    editor.create(driver("postgres"));
    assert_eq!(names(&editor), ["PostgreSQL", "SQLite", "PostgreSQL [2]"]);

    let config = &editor.get(postgres).unwrap().profile.config;
    assert_eq!((config.host.as_str(), config.port), ("localhost", 5432));
    let config = &editor.get(sqlite).unwrap().profile.config;
    assert_eq!((config.host.as_str(), config.port), ("", 0));
    assert!(editor.has_unsaved_changes());
    assert_eq!(changes(&editor)[1], (ChangeKind::Added, "SQLite".into()));
    let sql_server = editor.create(driver("sql server"));
    let config = &editor.get(sql_server).unwrap().profile.config;
    assert_eq!((config.host.as_str(), config.port), ("localhost", 1433));
    assert!(!fixture.directory.exists());
}

/// Edits the data source to connect to `engine` on `host`, and returns its mode.
fn moved(editor: &mut DataSourceEditor, id: SourceId, engine: Engine, host: &str) -> SslMode {
    let mut saved = editor.get(id).unwrap().clone();
    saved.profile.config.engine = engine;
    saved.profile.config.host = host.into();
    editor.edit(id, saved).unwrap();
    mode(editor, id)
}

fn mode(editor: &DataSourceEditor, id: SourceId) -> SslMode {
    editor.get(id).unwrap().profile.config.ssl_mode.clone()
}

const VERIFIED: SslMode = SslMode::VerifyFull { root_cert: None };

#[test]
fn the_ssl_mode_follows_the_host_until_one_is_picked() {
    let fixture = Fixture::new("editor-ssl-follows");
    let mut editor = DataSourceEditor::load(&fixture.open()).unwrap();
    let id = editor.create(driver("postgres"));
    let pg = Engine::Postgres;
    assert_eq!(mode(&editor, id), SslMode::Disable);
    assert_eq!(moved(&mut editor, id, pg, "db"), VERIFIED);
    assert_eq!(moved(&mut editor, id, pg, "127.0.0.1"), SslMode::Disable);
    let copy = editor.duplicate(id).unwrap();
    assert_eq!(moved(&mut editor, copy, pg, "db"), VERIFIED);

    // The one it already has is picked all the same.
    editor.set_ssl_mode(id, Some(SslMode::Disable)).unwrap();
    assert_eq!(moved(&mut editor, id, pg, "db"), SslMode::Disable);
    editor.set_ssl_mode(id, None).unwrap();
    assert_eq!(mode(&editor, id), VERIFIED);

    // A CA file typed in the form is a choice too.
    let mut saved = editor.get(id).unwrap().clone();
    let with_ca = SslMode::VerifyFull {
        root_cert: Some("/ca.pem".into()),
    };
    saved.profile.config.ssl_mode = with_ca.clone();
    editor.edit(id, saved).unwrap();
    assert_eq!(moved(&mut editor, id, pg, "localhost"), with_ca);
}

#[test]
fn another_engine_starts_from_its_own_default_ssl_mode() {
    let fixture = Fixture::new("editor-ssl-engine");
    let mut editor = DataSourceEditor::load(&fixture.open()).unwrap();
    let id = editor.create(driver("postgres"));
    editor.set_ssl_mode(id, Some(SslMode::Require)).unwrap();
    let mysql = moved(&mut editor, id, Engine::MySql, "db");
    assert_eq!(mysql, SslMode::Disable);
    assert_eq!(moved(&mut editor, id, Engine::Postgres, "db"), VERIFIED);
}

#[test]
fn a_saved_data_source_keeps_its_ssl_mode() {
    let fixture = Fixture::new("editor-ssl-saved");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let pg = Engine::Postgres;
    assert_eq!(moved(&mut editor, a, pg, "db"), SslMode::Disable);

    let b = editor.create(driver("postgres"));
    assert_eq!(moved(&mut editor, b, pg, "db"), VERIFIED);
    editor.apply(&store).unwrap();
    assert_eq!(moved(&mut editor, b, pg, "localhost"), VERIFIED);
}

#[test]
fn an_edit_is_unsaved_until_it_is_undone() {
    let fixture = Fixture::new("editor-edit");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let original = editor.get(a).unwrap().clone();

    let mut edited = original.clone();
    edited.profile.config.host = "db.example".into();
    edited.profile.config.host_addr = Some([127, 0, 0, 1].into());
    editor.edit(a, edited).unwrap();
    assert_eq!(editor.get(a).unwrap().profile.config.host, "db.example");
    assert_eq!(editor.get(a).unwrap().profile.config.host_addr, None);
    assert_eq!(changes(&editor), [(ChangeKind::Changed, "a".into())]);
    assert_eq!(store.load("a").unwrap(), original);

    editor.edit(a, original).unwrap();
    assert!(!editor.has_unsaved_changes());
}

#[test]
fn the_editor_keeps_its_own_secret_references() {
    let fixture = Fixture::new("editor-references");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let (a, b) = (id(&editor, "a"), id(&editor, "b"));
    let original = editor.get(a).unwrap().clone();

    let mut edited = original.clone();
    edited.profile.password = editor.get(b).unwrap().profile.password.clone();
    editor.edit(a, edited).unwrap();
    assert!(!editor.has_unsaved_changes());

    let mut without = original.clone();
    without.profile.password = None;
    editor.edit(a, without).unwrap();
    editor.edit(a, original).unwrap();
    assert!(!editor.has_unsaved_changes());
}

#[test]
fn a_name_another_data_source_has_is_refused() {
    let fixture = Fixture::new("editor-clash");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let b = id(&editor, "b");
    let taken = Err(EditError::NameTaken("a".into()));

    assert_eq!(editor.rename(b, "a"), taken);
    let mut edited = editor.get(b).unwrap().clone();
    edited.profile.config.name = "a".into();
    assert_eq!(editor.edit(b, edited), taken);
    assert!(!editor.has_unsaved_changes());
    assert_eq!(editor.rename(b, "b"), Ok(()));

    // A removed data source frees its name.
    editor.delete(id(&editor, "a")).unwrap();
    assert_eq!(editor.rename(b, "a"), Ok(()));
}

#[test]
fn a_duplicate_has_a_name_and_a_reference_of_its_own() {
    let fixture = Fixture::new("editor-duplicate");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let copy = editor.duplicate(a).unwrap();
    let again = editor.duplicate(a).unwrap();

    assert_eq!(names(&editor), ["a", "a [2]", "a [3]"]);
    let references = [a, copy, again].map(|id| reference(editor.get(id).unwrap()));
    assert_ne!(references[0], references[1]);
    assert_ne!(references[1], references[2]);
    assert_eq!(
        changes(&editor),
        [
            (ChangeKind::Added, "a [2]".into()),
            (ChangeKind::Added, "a [3]".into())
        ]
    );
}

#[test]
fn deleting_an_added_data_source_leaves_no_change() {
    let fixture = Fixture::new("editor-delete");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let added = editor.create(driver("sqlite"));
    editor.delete(added).unwrap();
    assert!(!editor.has_unsaved_changes());

    let a = id(&editor, "a");
    editor.delete(a).unwrap();
    assert!(names(&editor).is_empty());
    assert_eq!(changes(&editor), [(ChangeKind::Removed, "a".into())]);
    assert_eq!(on_disk(&fixture), [entry("a", "pw-a")]);
    assert_eq!(editor.delete(a), Err(EditError::UnknownSource));
    assert_eq!(editor.rename(a, "c"), Err(EditError::UnknownSource));
    assert_eq!(editor.duplicate(added), Err(EditError::UnknownSource));
    assert_eq!(
        editor.set_secret(a, Password, secret("x")),
        Err(EditError::UnknownSource)
    );
}

#[test]
fn discard_returns_to_what_is_saved_and_applying_then_writes_nothing() {
    let fixture = Fixture::new("editor-discard");
    let store = stored(&fixture, &["a", "b"]);
    let before = fixture.files();
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.create(driver("sqlite"));
    editor.duplicate(a).unwrap();
    editor.set_secret(a, Password, secret("other")).unwrap();
    editor.rename(a, "c").unwrap();
    editor.delete(id(&editor, "b")).unwrap();

    editor.discard();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(names(&editor), ["a", "b"]);
    editor.apply(&store).unwrap();
    assert_eq!(fixture.files(), before);
    assert_eq!(on_disk(&fixture), [entry("a", "pw-a"), entry("b", "pw-b")]);
}

#[test]
fn a_password_taken_back_leaves_the_saved_one() {
    let fixture = Fixture::new("editor-unset");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let copy = editor.duplicate(a).unwrap();
    let added = editor.create(driver("postgres"));
    for id in [a, copy, added] {
        editor.set_secret(id, Password, secret("typo")).unwrap();
        editor.unset_secret(id, Password).unwrap();
    }
    assert_eq!(editor.get(added).unwrap().profile.password, None);

    editor.apply(&store).unwrap();
    assert_eq!(
        on_disk(&fixture),
        [
            ("PostgreSQL".into(), None),
            entry("a", "pw-a"),
            entry("a [2]", "pw-a"),
        ]
    );
}

#[test]
fn debug_output_leaves_passwords_out() {
    let fixture = Fixture::new("editor-debug");
    let mut editor = DataSourceEditor::load(&fixture.open()).unwrap();
    let added = editor.create(driver("postgres"));
    editor
        .set_secret(added, Password, secret("hunter2"))
        .unwrap();
    assert_eq!(
        editor.get(added).unwrap().storage,
        PasswordStorage::Keychain
    );
    assert!(!format!("{editor:?}").contains("hunter2"));
}

#[test]
fn a_password_not_kept_for_good_is_asked_for() {
    let fixture = Fixture::new("editor-storage");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let added = editor.create(driver("postgres"));
    let uses = |editor: &DataSourceEditor, id| editor.get(id).unwrap().profile.password.is_some();

    editor
        .set_storage(added, Password, PasswordStorage::Never)
        .unwrap();
    assert!(uses(&editor, added));
    editor.set_secret(added, Password, secret("typo")).unwrap();
    editor.unset_secret(added, Password).unwrap();
    assert!(uses(&editor, added), "it is still asked for");
    editor
        .set_storage(added, Password, PasswordStorage::Keychain)
        .unwrap();
    assert!(!uses(&editor, added));
    assert!(!editor.lacks_secret(added, Password));

    editor
        .set_storage(a, Password, PasswordStorage::Never)
        .unwrap();
    editor
        .set_storage(a, Password, PasswordStorage::Keychain)
        .unwrap();
    assert_eq!(changes(&editor), [(ChangeKind::Added, "PostgreSQL".into())]);
    editor
        .set_storage(a, Password, PasswordStorage::Never)
        .unwrap();
    editor.apply(&store).unwrap();
    editor
        .set_storage(a, Password, PasswordStorage::Keychain)
        .unwrap();
    assert!(editor.lacks_secret(a, Password), "it was forgotten");
    editor.set_secret(a, Password, secret("again")).unwrap();
    assert!(!editor.lacks_secret(a, Password));
}

#[test]
fn one_data_source_goes_back_and_the_others_keep_their_changes() {
    let fixture = Fixture::new("editor-revert");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let (a, b) = (id(&editor, "a"), id(&editor, "b"));
    let added = editor.create(driver("postgres"));
    editor.rename(a, "c").unwrap();
    editor.set_secret(a, Password, secret("typo")).unwrap();
    editor
        .set_storage(b, Password, PasswordStorage::Never)
        .unwrap();

    editor.revert(a).unwrap();
    editor.revert(added).unwrap();
    assert_eq!(names(&editor), ["a", "b"]);
    assert_eq!(changes(&editor), [(ChangeKind::Changed, "b".into())]);

    // Its name has gone to another meanwhile.
    editor.rename(a, "c").unwrap();
    editor.rename(b, "a").unwrap();
    assert_eq!(editor.revert(a), Err(EditError::NameTaken("a".into())));
}
