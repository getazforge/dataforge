//! What a tunnel says of the way to its target.

use super::*;

#[tokio::test]
async fn a_target_is_reached_or_says_why_it_is_not() {
    use ChannelOpenFailure::{AdministrativelyProhibited, ConnectFailed};

    for (name, refuses, expected) in [
        ("reached", None, None),
        (
            "refused",
            Some(ConnectFailed),
            Some("the connection was refused or the name does not resolve"),
        ),
        (
            "prohibited",
            Some(AdministrativelyProhibited),
            Some("the server does not allow forwarding"),
        ),
    ] {
        let rules = |_: &Path| Rules {
            refuses,
            ..Rules::default()
        };
        let bastion = Bastion::start_with(name, rules).await;
        let tunnel = bastion.open(&SshAuth::Password, Some(PASSWORD)).await;
        let reached = tunnel.unwrap().reach_target().await;
        let why = reached.err().map(|err| err.to_string());
        let expected =
            expected.map(|reason| format!("the SSH server could not reach db:5432: {reason}"));
        assert_eq!(why, expected, "{name}");
    }
}

#[tokio::test]
async fn a_key_the_server_does_not_know_is_refused() {
    let rules = |_: &Path| Rules {
        certificates_only: true,
        ..Rules::default()
    };
    let bastion = Bastion::start_with("stranger", rules).await;
    let key = make_key(&bastion.folder, "key", &["-t", "ed25519"], "");

    let refused = bastion.open(&SshAuth::KeyFile(key), None).await;

    assert!(
        matches!(refused, Err(SshError::KeyRejected { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_host_that_is_not_there_is_named() {
    let bastion = Bastion::start("unreachable").await;
    let free = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let config = SshConfig {
        port,
        ..bastion.config(&SshAuth::Password)
    };
    let secret = Some(Secret::new(PASSWORD.to_owned()));

    let error = Tunnel::open(&config, secret, "db", 5432).await.unwrap_err();

    assert!(matches!(error, SshError::Connect { .. }), "{error:?}");
    let named = format!("cannot connect to the SSH server 127.0.0.1:{port}: ");
    assert!(error.to_string().starts_with(&named), "{error}");
}

#[tokio::test]
async fn a_host_that_says_nothing_is_not_waited_for() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let config = SshConfig {
        host: "127.0.0.1".to_owned(),
        port: listener.local_addr().unwrap().port(),
        user: "tunnel".to_owned(),
        auth: SshAuth::Password,
        known_hosts: "no-known-hosts".into(),
    };
    let secret = Some(Secret::new(PASSWORD.to_owned()));

    let opened = Tunnel::open(&config, secret, "db", 5432).await;

    assert!(matches!(opened, Err(SshError::Timeout)), "{opened:?}");
}

#[tokio::test]
async fn the_users_agent_is_not_given_to_a_server_that_asks() {
    let bastion = Bastion::start("forwarding").await;
    let _tunnel = bastion
        .open(&SshAuth::Password, Some(PASSWORD))
        .await
        .unwrap();

    let answered = async {
        loop {
            if let Some(opened) = *bastion.server.got_agent.lock().unwrap() {
                return opened;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let opened = tokio::time::timeout(Duration::from_secs(10), answered).await;
    assert!(!opened.expect("the client answers"));
}
