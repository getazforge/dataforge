use std::path::PathBuf;

use df_core::{SshAuth, SshConfig};
use df_driver_api::{Engine, SslMode};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::{
    add, click, fill, listed, main_window, names_on_disk, open, panel, save, shows, sources_open,
    sources_window, store,
};
use crate::data_sources::choices::Section;
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;

#[gpui_kit::test]
fn each_engine_has_the_sections_it_can_use(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-engines");
    let (_, cx) = open(&folder, cx);
    let every = [
        Section::General,
        Section::Ssh,
        Section::Ssl,
        Section::Options,
        Section::Properties,
    ];
    for (query, engine) in [
        ("postg", Engine::Postgres),
        ("mysql", Engine::MySql),
        ("maria", Engine::MariaDb),
        ("lite", Engine::Sqlite),
        ("server", Engine::SqlServer),
        ("mongo", Engine::MongoDb),
        ("redis", Engine::Redis),
    ] {
        add(query, cx);
        for section in every {
            let offered = Section::of(engine).contains(&section);
            assert_eq!(shows(section.id(), cx), offered, "{engine} {section:?}");
        }
        click("source-apply", cx);
    }
    assert!(!Section::of(Engine::Sqlite).contains(&Section::Ssh));
}

#[gpui_kit::test]
fn a_section_the_next_source_lacks_gives_way_to_general(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-kept");
    let (_, cx) = open(&folder, cx);
    add("lite", cx);
    click("source-apply", cx);
    add("postg", cx);
    click("source-apply", cx);

    click(Section::Ssh.id(), cx);
    assert!(shows("source-use-ssh", cx));
    click(("data-source", 0_usize), cx);
    assert!(!shows("source-use-ssh", cx));
    assert!(shows(Field::Database.id(), cx));
}

#[gpui_kit::test]
fn the_tunnel_is_saved_with_a_known_hosts_file_of_our_own(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-ssh");
    save(&folder, &["a"]);
    let (_, cx) = open(&folder, cx);
    let saved = || store(&folder).load("a").expect("it loads").profile.ssh;

    click(Section::Ssh.id(), cx);
    click("source-use-ssh", cx);
    fill(Field::SshHost, "bastion", cx);
    fill(Field::SshPort, "2222", cx);
    fill(Field::SshUser, "ops", cx);
    fill(Field::SshKey, "/keys/id_ed25519", cx);
    click("source-apply", cx);
    let ssh = SshConfig {
        host: "bastion".to_owned(),
        port: 2222,
        user: "ops".to_owned(),
        auth: SshAuth::KeyFile(PathBuf::from("/keys/id_ed25519")),
        known_hosts: folder.0.join("known_hosts"),
    };
    assert_eq!(saved(), Some(ssh.clone().into()));

    // Off and on again, before it is applied, is no change.
    click("source-use-ssh", cx);
    click("source-use-ssh", cx);
    click("source-apply", cx);
    assert_eq!(saved(), Some(ssh.into()));
    click("source-use-ssh", cx);
    click("source-apply", cx);
    assert_eq!(saved(), None);
}

#[gpui_kit::test]
fn the_ssl_mode_keeps_the_ca_file_through_the_modes_that_use_one(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-ssl");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    let panel = panel(&workspace, cx);
    click(Section::Ssl.id(), cx);

    panel.update(cx, |panel, cx| panel.choose_ssl_mode("Verify CA", cx));
    fill(Field::RootCert, "/ca.pem", cx);
    panel.update(cx, |panel, cx| {
        panel.choose_ssl_mode("Require", cx);
        panel.choose_ssl_mode("Verify CA and host", cx);
    });
    click("source-apply", cx);

    let saved = store(&folder).load("a").expect("it loads");
    let root_cert = Some(PathBuf::from("/ca.pem"));
    assert_eq!(
        saved.profile.config.ssl_mode,
        SslMode::VerifyFull { root_cert }
    );
}

#[gpui_kit::test]
fn the_ssl_mode_follows_the_host_until_one_is_picked(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-ssl-default");
    let (workspace, cx) = open(&folder, cx);
    add("postg", cx);
    let panel = panel(&workspace, cx);
    let shown = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, cx| {
            panel.ssl_mode.read(cx).selected_value().copied()
        })
    };
    assert_eq!(shown(cx), Some("Off"));
    fill(Field::Host, "db.example.test", cx);
    assert_eq!(shown(cx), Some("Verify CA and host"));
    fill(Field::Host, "127.0.0.1", cx);
    assert_eq!(shown(cx), Some("Off"));

    panel.update(cx, |panel, cx| panel.choose_ssl_mode("Require", cx));
    fill(Field::Host, "db.example.test", cx);
    click("source-apply", cx);
    assert_eq!(super::on_disk(&folder)[0].ssl_mode, SslMode::Require);
}

#[gpui_kit::test]
fn the_options_are_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-options");
    save(&folder, &["a"]);
    let (_, cx) = open(&folder, cx);

    click(Section::Options.id(), cx);
    click("source-read-only", cx);
    fill(Field::ApplicationName, "reports", cx);
    click("source-apply", cx);

    let saved = store(&folder).load("a").expect("it loads");
    assert!(!saved.profile.config.read_only);
    assert_eq!(saved.profile.application_name.as_deref(), Some("reports"));
}

#[gpui_kit::test]
fn a_chosen_file_goes_into_its_field(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-browse");
    let (workspace, cx) = open(&folder, cx);
    add("lite", cx);

    click("source-database-browse", cx);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/data/shop.db")]));

    assert_eq!(super::form(&workspace, cx)[3], "/data/shop.db");
    click("source-apply", cx);
    assert_eq!(super::on_disk(&folder)[0].database, "/data/shop.db");
}

#[gpui_kit::test]
fn ok_applies_and_closes_unless_something_was_not_written(cx: &mut TestAppContext) {
    let folder = Folder::new("sections-ok");
    let (_, cx) = open(&folder, cx);
    let main = main_window(cx);
    add("postg", cx);
    // Saved by someone else since the window opened.
    save(&folder, &["PostgreSQL"]);
    click("source-ok", cx);
    assert!(shows("source-error", cx));

    fill(Field::Name, "Shop", cx);
    click("source-ok", cx);
    assert!(!sources_open(main));
    assert_eq!(names_on_disk(&folder), ["PostgreSQL", "Shop"]);

    click("open-data-sources", main);
    let cx = sources_window(main);
    assert_eq!(listed(cx), ["PostgreSQL", "Shop"]);
    click("source-ok", cx);
    assert!(!sources_open(main));
}
