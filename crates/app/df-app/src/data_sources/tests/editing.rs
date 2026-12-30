use super::{
    add, click, fill, form, label, listed, names_on_disk, offered, on_disk, open, save, shows,
    store, type_text,
};
use crate::data_sources::form::Field;
use crate::workspace::tests::Folder;
use df_core::connection::PasswordStorage;
use df_driver_api::Engine;
use gpui_kit::TestAppContext;

#[gpui_kit::test]
fn the_picker_searches_the_engines_and_its_choice_fills_the_form(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-picker");
    let (_, cx) = open(&folder, cx);
    assert_eq!(listed(cx), [""; 0]);

    click("source-add", cx);
    assert_eq!(
        offered(cx),
        [
            "PostgreSQL",
            "MySQL",
            "MariaDB",
            "SQLite",
            "SQL Server",
            "MongoDB",
            "Redis"
        ]
    );
    type_text("lite", cx);
    assert_eq!(offered(cx), ["SQLite"]);
    cx.simulate_keystrokes("escape");
    assert_eq!(offered(cx), [""; 0]);
    assert_eq!(listed(cx), [""; 0]);
}

#[gpui_kit::test]
fn a_new_data_source_has_the_engines_defaults_and_apply_writes_the_edits(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-create");
    let (workspace, cx) = open(&folder, cx);

    add("postg", cx);
    assert_eq!(listed(cx), ["PostgreSQL"]);
    assert_eq!(label("source-engine", cx).as_deref(), Some("PostgreSQL"));
    assert_eq!(
        form(&workspace, cx),
        ["PostgreSQL", "localhost", "5432", "", "", ""]
    );
    assert_eq!(names_on_disk(&folder), [""; 0]);

    fill(Field::Name, "Shop", cx);
    fill(Field::Host, "db.example", cx);
    fill(Field::Port, "6000", cx);
    // What is not a port does not get in.
    type_text("x", cx);
    fill(Field::Database, "shop", cx);
    fill(Field::User, "audit", cx);
    assert_eq!(listed(cx), ["Shop"]);
    click("source-apply", cx);

    let [saved] = on_disk(&folder).try_into().expect("one profile");
    assert_eq!(saved.name, "Shop");
    assert_eq!(saved.engine, Engine::Postgres);
    assert_eq!((saved.host.as_str(), saved.port), ("db.example", 6000));
    assert_eq!(saved.database, "shop");
    assert_eq!(saved.user.as_deref(), Some("audit"));

    // An emptied user is no user.
    fill(Field::User, "", cx);
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[0].user, None);
}

#[gpui_kit::test]
fn a_mariadb_source_is_its_own_engine_on_its_own_port(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-mariadb");
    let (workspace, cx) = open(&folder, cx);

    add("maria", cx);

    assert_eq!(label("source-engine", cx).as_deref(), Some("MariaDB"));
    assert_eq!(
        form(&workspace, cx),
        ["MariaDB", "localhost", "3306", "", "", ""]
    );
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[0].engine, Engine::MariaDb);
}

#[gpui_kit::test]
fn a_redis_source_starts_on_the_local_server_without_a_user(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-redis");
    let (workspace, cx) = open(&folder, cx);

    add("redis", cx);

    assert_eq!(
        form(&workspace, cx),
        ["Redis", "localhost", "6379", "", "", ""]
    );
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[0].engine, Engine::Redis);
    assert_eq!(on_disk(&folder)[0].user, None);
}

#[gpui_kit::test]
fn an_edit_keeps_what_the_form_does_not_show(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-keeps");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    assert_eq!(
        form(&workspace, cx),
        ["a", "db", "5432", "shop", "audit", ""]
    );

    fill(Field::Host, "other", cx);
    click("source-apply", cx);

    let saved = store(&folder).load("a").expect("it loads");
    assert_eq!(saved.profile.config.host, "other");
    assert!(saved.profile.config.read_only);
    assert_eq!(saved.storage, PasswordStorage::Never);
}

#[gpui_kit::test]
fn a_sqlite_data_source_has_a_name_and_a_file(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-sqlite");
    let (_, cx) = open(&folder, cx);

    add("sqlite", cx);

    assert!(shows(Field::Database.id(), cx));
    for field in [Field::Host, Field::Port, Field::User, Field::Password] {
        assert!(!shows(field.id(), cx), "{field:?}");
    }
}

#[gpui_kit::test]
fn duplicate_and_delete_change_the_disk_once_applied(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-duplicate");
    save(&folder, &["a", "b"]);
    let (workspace, cx) = open(&folder, cx);

    click("source-duplicate", cx);
    assert_eq!(listed(cx), ["a", "b", "a [2]"]);
    assert_eq!(form(&workspace, cx)[0], "a [2]");
    assert_eq!(names_on_disk(&folder), ["a", "b"]);
    click("source-apply", cx);
    assert_eq!(names_on_disk(&folder), ["a", "a [2]", "b"]);

    click(("data-source", 1_usize), cx);
    click("source-delete", cx);
    assert_eq!(listed(cx), ["a", "a [2]"]);
    assert_eq!(form(&workspace, cx)[0], "a [2]");
    assert_eq!(names_on_disk(&folder), ["a", "a [2]", "b"]);
    click("source-apply", cx);
    assert_eq!(names_on_disk(&folder), ["a", "a [2]"]);
}

#[gpui_kit::test]
fn a_taken_name_is_refused_beside_the_field(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-taken");
    save(&folder, &["ab", "c"]);
    let (workspace, cx) = open(&folder, cx);
    click(("data-source", 1_usize), cx);

    // "a" is free on the way to "ab", which is not: the source keeps its own name.
    fill(Field::Name, "ab", cx);
    assert_eq!(
        label("source-name-error", cx).as_deref(),
        Some("there is already a connection called `ab`")
    );
    assert_eq!(listed(cx), ["ab", "c"]);
    fill(Field::Host, "other", cx);
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[1].host, "db", "nothing is written");

    fill(Field::Name, "", cx);
    assert_eq!(
        label("source-name-error", cx).as_deref(),
        Some("Name required")
    );

    fill(Field::Name, "abc", cx);
    assert_eq!(label("source-name-error", cx), None);
    click("source-apply", cx);
    assert_eq!(names_on_disk(&folder), ["ab", "abc"]);
    assert_eq!(form(&workspace, cx)[0], "abc");
}

#[gpui_kit::test]
fn revert_goes_back_to_what_is_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("sources-revert");
    save(&folder, &["a"]);
    let (workspace, cx) = open(&folder, cx);
    add("mysql", cx);
    assert_eq!(listed(cx), ["a", "MySQL"]);
    click("source-revert", cx);
    assert_eq!(listed(cx), ["a"]);

    fill(Field::Host, "other", cx);
    click("source-revert", cx);

    assert_eq!(listed(cx), ["a"]);
    assert_eq!(form(&workspace, cx)[1], "db");
    click("source-apply", cx);
    assert_eq!(on_disk(&folder)[0].host, "db");
}
