use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use forge_secrets::{MemoryStore, SecretError};

use super::*;

#[test]
fn what_was_applied_is_what_a_fresh_store_loads() {
    let fixture = Fixture::new("apply-round-trip");
    let store = stored(&fixture, &["edit", "copy", "drop"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();

    let created = editor.create(driver("sqlite"));
    let mut saved = editor.get(created).unwrap().clone();
    saved.profile.config.name = "file".into();
    saved.profile.config.database = "data/shop.sqlite".into();
    editor.edit(created, saved).unwrap();
    let edit = id(&editor, "edit");
    let mut saved = editor.get(edit).unwrap().clone();
    saved.profile.config.host = "db.example".into();
    editor.edit(edit, saved).unwrap();
    editor.duplicate(id(&editor, "copy")).unwrap();
    editor.delete(id(&editor, "drop")).unwrap();
    let mut expected: Vec<_> = editor.sources().map(|(_, saved)| saved.clone()).collect();
    expected.sort_by(|a, b| a.profile.config.name.cmp(&b.profile.config.name));

    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(fixture.open().load_all().unwrap(), expected);
    assert_eq!(
        on_disk(&fixture),
        [
            entry("copy", "pw-copy"),
            entry("copy [2]", "pw-copy"),
            entry("edit", "pw-edit"),
            ("file".into(), None),
        ]
    );
    assert!(fixture.files().iter().all(|file| !file.contains("pw-")));
    // Applying again has nothing to do.
    editor.apply(&store).unwrap();
}

#[test]
fn renamed_data_sources_keep_their_passwords_through_swapped_names() {
    let fixture = Fixture::new("apply-swap");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let (a, b) = (id(&editor, "a"), id(&editor, "b"));
    let old = reference(editor.get(a).unwrap());
    editor.rename(a, "aside").unwrap();
    editor.rename(b, "a").unwrap();
    editor.rename(a, "b").unwrap();
    let names = |editor: &DataSourceEditor| {
        let mut names = editor.stored_names();
        [a, b].map(|id| names.find(|(other, _)| *other == id).unwrap().1.to_owned())
    };
    assert_eq!(names(&editor), ["a", "b"]);

    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(names(&editor), ["b", "a"]);
    assert_eq!(on_disk(&fixture), [entry("a", "pw-b"), entry("b", "pw-a")]);
    assert_eq!(fixture.keychain.get(&old).unwrap(), None);
}

#[test]
fn a_copy_can_take_the_name_of_its_removed_original() {
    let fixture = Fixture::new("apply-replace");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let copy = editor.duplicate(a).unwrap();
    let second = editor.duplicate(copy).unwrap();
    editor.delete(a).unwrap();
    editor.delete(copy).unwrap();
    editor.rename(second, "a").unwrap();

    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(on_disk(&fixture), [entry("a", "pw-a")]);
}

#[test]
fn a_new_password_reaches_the_copy_only_if_it_came_first() {
    let fixture = Fixture::new("apply-passwords");
    let store = stored(&fixture, &["a"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.duplicate(a).unwrap();
    editor.set_secret(a, Password, secret("new")).unwrap();
    editor.duplicate(a).unwrap();
    assert_eq!(changes(&editor)[0], (ChangeKind::Changed, "a".into()));

    editor.apply(&store).unwrap();
    assert_eq!(
        on_disk(&fixture),
        [
            entry("a", "new"),
            entry("a [2]", "pw-a"),
            entry("a [3]", "new")
        ]
    );
}

#[test]
fn a_session_password_goes_to_the_store_and_not_to_disk() {
    let fixture = Fixture::new("apply-session");
    let store = fixture.open();
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let added = editor.create(driver("postgres"));
    let mut saved = editor.get(added).unwrap().clone();
    saved.storage = PasswordStorage::Session;
    editor.edit(added, saved).unwrap();
    editor
        .set_secret(added, Password, secret("pw-session"))
        .unwrap();
    editor.apply(&store).unwrap();

    editor.rename(added, "renamed").unwrap();
    editor.apply(&store).unwrap();

    let saved = store.load("renamed").unwrap();
    let password = store.password(&saved, |_| None).unwrap().unwrap();
    assert_eq!(password.as_str(), "pw-session");
    assert_eq!(fixture.keychain.get(&reference(&saved)).unwrap(), None);
    assert!(fixture.files().iter().all(|f| !f.contains("pw-session")));
}

#[test]
fn a_name_saved_by_someone_else_is_not_overwritten() {
    let fixture = Fixture::new("apply-external");
    let store = fixture.open();
    let mut editor = DataSourceEditor::load(&store).unwrap();
    editor.create(driver("postgres"));
    stored(&fixture, &["PostgreSQL"]);

    let error = editor.apply(&store).unwrap_err();
    assert!(matches!(error, ProfileError::NameTaken(name) if name == "PostgreSQL"));
    assert!(editor.has_unsaved_changes());
    assert_eq!(on_disk(&fixture), [entry("PostgreSQL", "pw-PostgreSQL")]);
}

/// A keychain that refuses to set or delete while told to.
#[derive(Debug, Default)]
struct Flaky {
    held: Arc<MemoryStore>,
    refuse_set: AtomicBool,
    refuse_delete: AtomicBool,
}

impl Flaky {
    fn check(refuse: &AtomicBool) -> Result<(), SecretError> {
        if refuse.load(Ordering::Relaxed) {
            return Err(SecretError::Unavailable("locked".into()));
        }
        Ok(())
    }
}

impl SecretStore for Flaky {
    fn get(&self, reference: &SecretRef) -> Result<Option<Secret>, SecretError> {
        self.held.get(reference)
    }

    fn set(&self, reference: &SecretRef, secret: Secret) -> Result<(), SecretError> {
        Self::check(&self.refuse_set)?;
        self.held.set(reference, secret)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        Self::check(&self.refuse_delete)?;
        self.held.delete(reference)
    }
}

fn flaky(fixture: &Fixture) -> (Arc<Flaky>, ProfileStore) {
    let keychain = Arc::new(Flaky {
        held: fixture.keychain.clone(),
        ..Flaky::default()
    });
    let store = ProfileStore::new(&fixture.directory, keychain.clone());
    (keychain, store)
}

#[test]
fn a_failed_write_keeps_what_is_left_unsaved() {
    let fixture = Fixture::new("apply-failed");
    stored(&fixture, &["a", "gone"]);
    let (keychain, store) = flaky(&fixture);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    editor.delete(id(&editor, "gone")).unwrap();
    let added = editor.create(driver("postgres"));
    editor.set_secret(added, Password, secret("typed")).unwrap();

    keychain.refuse_set.store(true, Ordering::Relaxed);
    let error = editor.apply(&store).unwrap_err();
    assert!(matches!(error, ProfileError::Secret(_)));
    // The removal went through; the addition is still there to apply.
    assert_eq!(changes(&editor), [(ChangeKind::Added, "PostgreSQL".into())]);
    assert_eq!(on_disk(&fixture), [entry("a", "pw-a")]);

    keychain.refuse_set.store(false, Ordering::Relaxed);
    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(
        on_disk(&fixture),
        [entry("PostgreSQL", "typed"), entry("a", "pw-a")]
    );
}

#[test]
fn a_rename_that_fails_halfway_can_be_applied_again() {
    let fixture = Fixture::new("apply-half-rename");
    stored(&fixture, &["a"]);
    let (keychain, store) = flaky(&fixture);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    editor.rename(id(&editor, "a"), "b").unwrap();

    // The copy is written; the old profile cannot be forgotten.
    keychain.refuse_delete.store(true, Ordering::Relaxed);
    editor.apply(&store).unwrap_err();
    assert_eq!(names(&editor), ["b"]);
    assert!(editor.has_unsaved_changes());

    keychain.refuse_delete.store(false, Ordering::Relaxed);
    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(on_disk(&fixture), [entry("b", "pw-a")]);
}

#[test]
fn a_new_order_is_unsaved_until_applied() {
    let fixture = Fixture::new("apply-order");
    let store = stored(&fixture, &["a", "b", "c"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let (a, b, c) = (id(&editor, "a"), id(&editor, "b"), id(&editor, "c"));
    editor.move_to(c, a).unwrap();
    assert_eq!(names(&editor), ["c", "a", "b"]);
    assert!(editor.has_unsaved_changes());
    assert!(changes(&editor).is_empty());
    editor.discard();
    assert_eq!(names(&editor), ["a", "b", "c"]);
    assert!(!editor.has_unsaved_changes());

    editor.move_to(a, c).unwrap();
    editor.rename(b, "z").unwrap();
    editor.duplicate(c).unwrap();
    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    let mut editor = DataSourceEditor::load(&fixture.open()).unwrap();
    assert_eq!(names(&editor), ["z", "c", "a", "c [2]"]);

    // Removing one leaves the others in place, and an added one can be moved among them.
    editor.delete(id(&editor, "c")).unwrap();
    let added = editor.create(driver("sqlite"));
    editor.rename(added, "new").unwrap();
    editor.move_to(added, id(&editor, "z")).unwrap();
    editor.apply(&store).unwrap();
    let editor = DataSourceEditor::load(&fixture.open()).unwrap();
    assert_eq!(names(&editor), ["new", "z", "a", "c [2]"]);
}

#[test]
fn a_label_is_a_change_like_any_other() {
    let fixture = Fixture::new("apply-label");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    let label = SourceLabel {
        color: Some(SourceColor::Red),
        environment: Some(Environment::Production),
        no_history: true,
    };
    editor.set_label(a, label).unwrap();
    assert_eq!(changes(&editor), [(ChangeKind::Changed, "a".into())]);
    editor.discard();
    assert_eq!(editor.label(a), Some(SourceLabel::default()));

    editor.set_label(a, label).unwrap();
    editor.rename(a, "renamed").unwrap();
    let copy = editor.duplicate(a).unwrap();
    editor.apply(&store).unwrap();
    assert!(!editor.has_unsaved_changes());
    assert_eq!(editor.label(copy), Some(label));
    let editor = DataSourceEditor::load(&fixture.open()).unwrap();
    assert_eq!(names(&editor), ["b", "renamed", "renamed [2]"]);
    for name in ["renamed", "renamed [2]"] {
        assert_eq!(editor.label(id(&editor, name)), Some(label), "{name}");
    }
}

#[test]
fn a_storage_mode_written_elsewhere_is_not_undone_by_applying() {
    let fixture = Fixture::new("apply-storage");
    let store = stored(&fixture, &["a", "b"]);
    let mut editor = DataSourceEditor::load(&store).unwrap();
    let a = id(&editor, "a");
    editor.rename(a, "renamed").unwrap();
    store
        .set_storage("a", Password, PasswordStorage::Never, None)
        .unwrap();

    editor.storage_written("a", Password, PasswordStorage::Never);
    assert_eq!(
        changes(&editor),
        [(ChangeKind::Changed, "renamed".to_owned())]
    );
    editor.apply(&store).unwrap();

    let storage = |name: &str| store.load(name).unwrap().storage;
    assert_eq!(storage("renamed"), PasswordStorage::Never);
    assert_eq!(storage("b"), PasswordStorage::Keychain);
    assert_eq!(
        on_disk(&fixture),
        [
            ("b".to_owned(), Some("pw-b".to_owned())),
            ("renamed".to_owned(), None)
        ]
    );
}
