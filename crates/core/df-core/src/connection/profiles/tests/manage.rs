use forge_secrets::SecretError;

use super::*;

const STORAGES: [PasswordStorage; 3] = [
    PasswordStorage::Never,
    PasswordStorage::Session,
    PasswordStorage::Keychain,
];

#[derive(Clone, Copy, Debug)]
enum Operation {
    Delete,
    Rename,
    Duplicate,
}

const OPERATIONS: [Operation; 3] = [Operation::Delete, Operation::Rename, Operation::Duplicate];

impl Operation {
    fn run(self, store: &ProfileStore, name: &str, new_name: &str) -> Result<(), ProfileError> {
        let reference = SecretRef::new("ref-2");
        match self {
            Self::Delete => store.delete(name),
            Self::Rename => store.rename(name, new_name, reference),
            Self::Duplicate => store.duplicate(name, new_name, reference),
        }
    }

    /// The profiles that exist afterwards, with the reference each one holds.
    fn leaves(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Delete => &[],
            Self::Rename => &[("new", "ref-2")],
            Self::Duplicate => &[("new", "ref-2"), ("prod", "ref-1")],
        }
    }
}

/// The password one connect through `with_password` sends, answering any prompt with
/// `typed`.
async fn sent(store: &ProfileStore, profile: &SavedProfile) -> Option<String> {
    store
        .with_password(
            profile,
            |_| secret("typed"),
            async |secrets| {
                Ok(password(&profile.profile, &secrets)?.map(|secret| secret.to_string()))
            },
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn where_each_password_is_afterwards() {
    for storage in STORAGES {
        for operation in OPERATIONS {
            let case = format!("{operation:?} {storage:?}");
            let fixture = Fixture::new(&format!("manage-{operation:?}-{storage:?}"));
            let original = saved("prod", storage);
            let store = fixture.open();
            store.save(&original, secret("stored")).unwrap();

            operation.run(&store, "prod", "new").unwrap();

            let profiles = store.load_all().unwrap();
            let expected: Vec<_> = operation
                .leaves()
                .iter()
                .map(|&(name, reference)| {
                    let mut profile = saved(name, storage);
                    profile.profile.password = Some(SecretRef::new(reference));
                    profile
                })
                .collect();
            assert_eq!(profiles, expected, "{case}");
            for reference in ["ref-1", "ref-2"] {
                let held = operation.leaves().iter().any(|&(_, r)| r == reference);
                let kept = (held && storage == PasswordStorage::Keychain).then_some("stored");
                assert_eq!(
                    fixture.in_keychain(reference).as_deref(),
                    kept,
                    "{case} {reference}"
                );
                let session = store.session.get(&SecretRef::new(reference)).unwrap();
                assert_eq!(
                    session.is_some(),
                    held && storage == PasswordStorage::Session,
                    "{case} {reference}"
                );
            }
            let password = match storage {
                PasswordStorage::Never => "typed",
                PasswordStorage::Session | PasswordStorage::Keychain => "stored",
            };
            for profile in &profiles {
                assert_eq!(
                    sent(&store, profile).await.as_deref(),
                    Some(password),
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn a_session_password_this_process_never_had_is_not_copied() {
    let fixture = Fixture::new("manage-forgotten");
    fixture
        .open()
        .save(&saved("prod", PasswordStorage::Session), secret("stored"))
        .unwrap();

    let store = fixture.open();
    store
        .rename("prod", "new", SecretRef::new("ref-2"))
        .unwrap();

    let renamed = store.load("new").unwrap();
    assert_eq!(resolve(&store, &renamed, "typed"), ("typed".into(), true));
}

#[test]
fn a_profile_without_a_password_stays_without_one() {
    for operation in OPERATIONS {
        let fixture = Fixture::new(&format!("manage-open-{operation:?}"));
        let mut profile = saved("prod", PasswordStorage::Keychain);
        profile.profile.password = None;
        let store = fixture.open();
        store.save(&profile, None).unwrap();

        operation.run(&store, "prod", "new").unwrap();

        let profiles = store.load_all().unwrap();
        assert_eq!(profiles.len(), operation.leaves().len(), "{operation:?}");
        assert!(
            profiles
                .iter()
                .all(|saved| saved.profile.password.is_none()),
            "{operation:?}"
        );
        assert_eq!(fixture.in_keychain("ref-2"), None);
    }
}

#[test]
fn a_refused_operation_changes_nothing() {
    for storage in STORAGES {
        let fixture = Fixture::new(&format!("manage-refused-{storage:?}"));
        let store = fixture.open();
        let original = saved("prod", storage);
        let mut other = saved("other", storage);
        other.profile.password = Some(SecretRef::new("ref-3"));
        store.save(&original, secret("stored")).unwrap();
        store.save(&other, secret("theirs")).unwrap();
        let untouched = || {
            let mut files = fixture.files();
            files.sort();
            let session = |reference| {
                let password = store.session.get(&SecretRef::new(reference)).unwrap();
                password.map(|secret| secret.to_string())
            };
            let secrets = ["ref-1", "ref-2", "ref-3"]
                .map(|reference| (fixture.in_keychain(reference), session(reference)));
            (files, secrets)
        };
        let before = untouched();

        for operation in OPERATIONS {
            assert!(
                matches!(
                    operation.run(&store, "gone", "new"),
                    Err(ProfileError::NotFound(name)) if name == "gone"
                ),
                "{operation:?} {storage:?}"
            );
        }
        for taken in ["other", "prod"] {
            for operation in [Operation::Rename, Operation::Duplicate] {
                assert!(
                    matches!(
                        operation.run(&store, "prod", taken),
                        Err(ProfileError::NameTaken(name)) if name == taken
                    ),
                    "{operation:?} to {taken}, {storage:?}"
                );
            }
        }
        for result in [
            store.rename("prod", "new", SecretRef::new("ref-1")),
            store.duplicate("prod", "new", SecretRef::new("ref-1")),
        ] {
            assert!(matches!(
                result,
                Err(ProfileError::SharedSecretReference(name)) if name == "prod"
            ));
        }
        assert_eq!(untouched(), before, "{storage:?}");
    }
}

/// A keychain that is locked when asked to forget.
#[derive(Debug)]
struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &SecretRef) -> Result<Option<Secret>, SecretError> {
        Ok(None)
    }

    fn set(&self, _: &SecretRef, _: Secret) -> Result<(), SecretError> {
        Ok(())
    }

    fn delete(&self, _: &SecretRef) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("locked".into()))
    }
}

#[test]
fn a_password_that_cannot_be_forgotten_keeps_its_profile() {
    let fixture = Fixture::new("manage-locked");
    let profile = saved("prod", PasswordStorage::Keychain);
    fixture.open().save(&profile, None).unwrap();

    let store = ProfileStore::new(&fixture.directory, Arc::new(Locked));
    assert!(matches!(store.delete("prod"), Err(ProfileError::Secret(_))));
    assert_eq!(store.load("prod").unwrap(), profile);
}

#[test]
fn a_label_survives_a_restart_and_what_is_done_to_its_profile() {
    let fixture = Fixture::new("label");
    let store = fixture.open();
    let profile = saved("a", PasswordStorage::Never);
    let label = SourceLabel {
        color: Some(SourceColor::Red),
        environment: Some(Environment::Production),
        no_history: true,
    };
    store
        .save_listed(&profile, None, |listing| Listing { label, ..listing })
        .unwrap();
    assert_eq!(fixture.open().label("a").unwrap(), label);
    assert_eq!(fixture.open().load("a").unwrap(), profile);

    store.save(&profile, None).unwrap();
    store
        .duplicate("a", "copy", SecretRef::new("copy"))
        .unwrap();
    store.rename("a", "b", SecretRef::new("renamed")).unwrap();
    let store = fixture.open();
    assert_eq!(store.label("b").unwrap(), label);
    assert_eq!(store.label("copy").unwrap(), label);
}

#[test]
fn a_file_without_a_label_or_a_place_still_loads() {
    let fixture = Fixture::new("no-label");
    let store = fixture.open();
    store
        .save(&saved("a", PasswordStorage::Never), None)
        .unwrap();
    let file = &fixture.files()[0];
    for key in ["color", "environment", "position"] {
        assert!(!file.contains(key), "{file}");
    }
    assert_eq!(store.label("a").unwrap(), SourceLabel::default());
}

#[test]
fn profiles_keep_the_order_they_are_given() {
    let fixture = Fixture::new("order");
    let store = fixture.open();
    for name in ["a", "b", "c", "d"] {
        store
            .save(&saved(name, PasswordStorage::Never), None)
            .unwrap();
    }
    let names = || -> Vec<String> {
        let saved = fixture.open().load_all().unwrap();
        saved.into_iter().map(|s| s.profile.config.name).collect()
    };
    store.set_order(&["c", "b"]).unwrap();
    assert_eq!(names(), ["c", "b", "a", "d"]);
    store.rename("c", "z", SecretRef::new("z")).unwrap();
    store.duplicate("b", "e", SecretRef::new("e")).unwrap();
    assert_eq!(names(), ["z", "b", "a", "d", "e"]);
}

#[test]
fn a_password_no_longer_stored_is_gone_and_one_given_is_stored_again() {
    let fixture = Fixture::new("manage-storage");
    let store = fixture.open();
    let original = saved("prod", PasswordStorage::Keychain);
    store.save(&original, secret("stored")).unwrap();
    let reference = SecretRef::new("ref-1");

    store
        .set_storage("prod", PasswordStorage::Never, None)
        .unwrap();
    let never = store.load("prod").unwrap();
    assert_eq!(never, saved("prod", PasswordStorage::Never));
    assert_eq!(fixture.keychain.get(&reference).unwrap(), None);
    assert_eq!(resolve(&store, &never, "typed"), ("typed".into(), true));

    store
        .set_storage("prod", PasswordStorage::Keychain, secret("again"))
        .unwrap();
    let kept = store.load("prod").unwrap();
    assert_eq!(kept, original);
    assert_eq!(store.password(&kept, no_prompt).unwrap(), secret("again"));

    let missing = store.set_storage("gone", PasswordStorage::Never, None);
    assert!(matches!(missing, Err(ProfileError::NotFound(_))));
}

#[test]
fn a_rename_keeps_ai_access_and_a_copy_starts_without_it() {
    let fixture = Fixture::new("ai-access");
    let store = fixture.open();
    let mut profile = saved("a", PasswordStorage::Never);
    profile.ai_access = AiAccess::ReadOnly;
    store.save(&profile, None).unwrap();

    store
        .duplicate("a", "copy", SecretRef::new("copy"))
        .unwrap();
    store.rename("a", "b", SecretRef::new("renamed")).unwrap();

    let store = fixture.open();
    assert_eq!(store.load("b").unwrap().ai_access, AiAccess::ReadOnly);
    assert_eq!(store.load("copy").unwrap().ai_access, AiAccess::Off);
}

#[test]
fn a_file_from_before_ai_access_loads_as_off() {
    let fixture = Fixture::new("before-ai-access");
    let mut profile = saved("a", PasswordStorage::Never);
    profile.ai_access = AiAccess::ReadOnly;
    fixture.open().save(&profile, None).unwrap();
    let path = file::path(&fixture.open().directory, "a");
    let written = std::fs::read_to_string(&path).unwrap();
    let older = written.replace(",\n  \"ai_access\": \"read_only\"", "");
    assert_ne!(older, written, "{written}");
    std::fs::write(&path, older).unwrap();

    assert_eq!(fixture.open().load("a").unwrap().ai_access, AiAccess::Off);
}
