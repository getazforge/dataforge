//! When a session asks for its password, and what it does with the answer.

use std::path::Path;
use std::sync::Arc;

use df_core::CoreError;
use df_core::connection::{PasswordStorage, ProfileError, ProfileStore};
use df_driver_api::{Engine, SslMode};
use df_test_tls::{Identity, Protocol, front};
use forge_secrets::{MemoryStore, Secret};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::password::{CertificateRequest, Question, Questions};
use super::tests::profile;
use super::{ActiveSource, Core, Opener, profile_store};
use crate::workspace::tests::Folder;

/// Nothing listens there, so a session that has its password is refused at once.
const NO_SERVER: u16 = 1;

fn source(storage: PasswordStorage, port: u16) -> ActiveSource {
    let store = ProfileStore::new(Path::new("unused"), Arc::new(MemoryStore::default()));
    let store = Arc::new(store);
    let saved = profile("asked", Engine::Postgres, port, storage);
    ActiveSource { store, saved }
}

fn asking(source: ActiveSource) -> (Core, UnboundedReceiver<Question>) {
    let (passwords, requests) = unbounded_channel();
    let mut core = Core::new(source);
    core.questions = Questions::new(passwords);
    (core, requests)
}

fn secret(text: &str) -> Option<Secret> {
    Some(Secret::new(text.to_owned()))
}

/// Answers the next request, which must be there by the time the core waits.
async fn answer(requests: &mut UnboundedReceiver<Question>, typed: Option<Secret>) {
    let request = requests.recv().await.expect("the core is alive");
    let Question::Password(request) = request else {
        panic!("expected a password to be asked for");
    };
    assert_eq!(request.source, "asked");
    assert!(request.reply.send(typed).is_ok(), "the core waits");
}

fn is_missing(error: &CoreError) -> bool {
    matches!(error, CoreError::Profile(ProfileError::MissingPassword(name)) if name == "asked")
}

async fn error_of(core: &Core) -> CoreError {
    core.session(Opener::Explorer)
        .await
        .expect_err("no session can open")
}

#[tokio::test]
async fn a_password_never_kept_is_asked_for_by_every_session() {
    let (core, mut requests) = asking(source(PasswordStorage::Never, NO_SERVER));

    for _ in 0..2 {
        let (error, ()) = tokio::join!(error_of(&core), answer(&mut requests, secret("typed")));
        // It went on to connect.
        assert!(error.driver_error().is_some(), "{error}");
    }
}

#[tokio::test]
async fn cancelling_fails_for_want_of_a_password() {
    let (core, mut requests) = asking(source(PasswordStorage::Never, NO_SERVER));

    let (error, ()) = tokio::join!(error_of(&core), answer(&mut requests, None));

    assert!(is_missing(&error), "{error}");
}

#[tokio::test]
async fn sessions_opened_together_ask_once_for_a_password_kept_for_the_session() {
    let (core, mut requests) = asking(source(PasswordStorage::Session, NO_SERVER));

    let (first, second, ()) = tokio::join!(
        error_of(&core),
        error_of(&core),
        answer(&mut requests, secret("typed"))
    );

    assert!(first.driver_error().is_some(), "{first}");
    assert!(second.driver_error().is_some(), "{second}");
    assert!(requests.try_recv().is_err());
    let source = core.source();
    let kept = source
        .store
        .password(&source.saved, |_| panic!("it is kept"));
    assert_eq!(kept.expect("memory can be read"), secret("typed"));
}

#[tokio::test]
async fn sessions_opened_together_ask_one_after_the_other() {
    let (core, mut requests) = asking(source(PasswordStorage::Never, NO_SERVER));

    let answers = async {
        let first = requests.recv().await.expect("the first session asks");
        tokio::task::yield_now().await;
        assert!(requests.try_recv().is_err(), "the second waits its turn");
        drop(first);
        answer(&mut requests, None).await;
    };
    let (first, second, ()) = tokio::join!(error_of(&core), error_of(&core), answers);

    assert!(is_missing(&first) && is_missing(&second));
}

#[tokio::test]
async fn work_nobody_asked_for_fails_without_a_question() {
    let (core, mut requests) = asking(source(PasswordStorage::Never, NO_SERVER));

    let error = core.session_without_asking(Opener::Explorer).await;

    assert!(is_missing(&error.expect_err("no password is known")));
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn a_storage_changed_on_disk_applies_to_the_next_session() {
    let folder = Folder::new("password-storage-change");
    let keychain = Arc::new(MemoryStore::default());
    let settings = profile_store(&folder.0, keychain.clone());
    let saved = profile(
        "asked",
        Engine::Postgres,
        NO_SERVER,
        PasswordStorage::Keychain,
    );
    settings
        .save(&saved, secret("stored"))
        .expect("the folder is writable");
    let store = Arc::new(profile_store(&folder.0, keychain));
    let (core, mut requests) = asking(ActiveSource { store, saved });
    let error = error_of(&core).await;
    assert!(error.driver_error().is_some(), "{error}");

    let change = |storage, password| {
        settings
            .set_storage("asked", storage, password)
            .expect("the folder is writable");
    };
    change(PasswordStorage::Never, None);
    let (error, ()) = tokio::join!(error_of(&core), answer(&mut requests, None));
    assert!(is_missing(&error), "{error}");

    change(PasswordStorage::Keychain, secret("again"));
    let error = error_of(&core).await;
    assert!(error.driver_error().is_some(), "{error}");
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
#[ignore = "needs the dfaudit-pg-a container"]
async fn a_live_server_takes_the_typed_password_and_refuses_a_wrong_one() {
    let (core, mut requests) = asking(source(PasswordStorage::Session, 55432));

    let (error, ()) = tokio::join!(error_of(&core), answer(&mut requests, secret("wrong")));
    assert!(error.driver_error().is_some(), "{error}");

    // The wrong one was not kept, so it asks again.
    let (session, ()) = tokio::join!(
        core.session(Opener::Explorer),
        answer(&mut requests, secret("Audit_pass1!"))
    );
    let mut session = session.expect("it connects");
    session.server_info().await.expect("the server answers");
}

/// A server that presents a certificate made for the run, and the source of it, saved in
/// `folder`. Nothing is behind it: a session it is trusted for ends right after.
async fn untrusted(folder: &Folder) -> (Identity, ActiveSource) {
    let identity = Identity::new(&std::env::temp_dir(), &folder_name(folder), 2);
    let upstream = format!("127.0.0.1:{NO_SERVER}");
    let (port, _) = front(&identity, Protocol::Postgres, upstream).await;
    let store = Arc::new(profile_store(&folder.0, Arc::new(MemoryStore::default())));
    let mut saved = profile("asked", Engine::Postgres, port, PasswordStorage::Never);
    saved.profile.config.ssl_mode = SslMode::VerifyFull { root_cert: None };
    store.save(&saved, None).expect("the folder is writable");
    (identity, ActiveSource { store, saved })
}

fn folder_name(folder: &Folder) -> String {
    let name = folder.0.file_name().expect("a folder has a name");
    format!("{}-certificate", name.to_string_lossy())
}

/// Answers the next question, which is about a certificate, saving it as the UI does.
async fn answer_certificate(
    requests: &mut UnboundedReceiver<Question>,
    store: &ProfileStore,
    trust: bool,
) {
    let Some(Question::Certificate(request)) = requests.recv().await else {
        panic!("expected a certificate to be asked about");
    };
    let CertificateRequest {
        server,
        certificate,
        reply,
    } = request;
    if trust {
        store
            .trust_certificate("asked", &server, &certificate.pem)
            .expect("saved");
    }
    assert!(reply.send(trust).is_ok(), "the core waits");
}

fn is_refused_certificate(error: &CoreError) -> bool {
    let error = error.driver_error();
    error.is_some_and(|error| error.refused_certificate.is_some())
}

#[tokio::test]
async fn a_refused_certificate_is_asked_about_and_then_connected_to() {
    let folder = Folder::new("certificate-asked");
    let (_identity, source) = untrusted(&folder).await;
    let store = source.store.clone();
    let (core, mut requests) = asking(source);

    let answers = async {
        answer(&mut requests, secret("typed")).await;
        answer_certificate(&mut requests, &store, false).await;
    };
    let (error, ()) = tokio::join!(error_of(&core), answers);
    assert!(is_refused_certificate(&error), "{error}");

    // The password typed serves both attempts, and the next session finds it trusted.
    for trusts in [true, false] {
        let answers = async {
            answer(&mut requests, secret("typed")).await;
            if trusts {
                answer_certificate(&mut requests, &store, true).await;
            }
        };
        let (error, ()) = tokio::join!(error_of(&core), answers);
        assert!(!is_refused_certificate(&error), "{error}");
        assert!(requests.try_recv().is_err());
    }
}

#[tokio::test]
async fn sessions_refused_together_ask_once_about_the_certificate() {
    let folder = Folder::new("certificate-together");
    let (_identity, mut source) = untrusted(&folder).await;
    source.saved.profile.password = None;
    source.store.save(&source.saved, None).expect("saved");
    let store = source.store.clone();
    let (core, mut requests) = asking(source);

    let (first, second, ()) = tokio::join!(
        error_of(&core),
        error_of(&core),
        answer_certificate(&mut requests, &store, true)
    );
    for error in [first, second] {
        assert!(!is_refused_certificate(&error), "{error}");
    }
    assert!(requests.try_recv().is_err());
}
