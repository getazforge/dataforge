use std::ffi::OsStr;
use std::path::PathBuf;

use forge_secrets::{MemoryStore, Secret, SecretRef};
use forge_ssh::{SshAuth, SshConfig};

use super::*;
use crate::dump::{command_line, dump, read_script, restore, restore_command_line};
use crate::transfer::TableId;

const PASSWORD: &str = r#"s3cret "Pass" \ # ;"#;

const CONNECTION: &str = "--host=db.example --port=3307 --protocol=tcp --user=audit \
                          --ssl-mode=DISABLED --get-server-public-key";

fn profile() -> (ConnectionProfile, MemoryStore) {
    let secrets = MemoryStore::default();
    let reference = SecretRef::new("shop");
    secrets
        .set(&reference, Secret::new(PASSWORD.to_owned()))
        .expect("the memory store accepts any secret");
    let profile = ConnectionProfile {
        config: ConnectionConfig {
            name: "shop".to_owned(),
            engine: Engine::MySql,
            host: "db.example".to_owned(),
            host_addr: None,
            port: 3307,
            database: "shop".to_owned(),
            user: Some("audit".to_owned()),
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        },
        password: Some(reference),
        application_name: None,
        ssh: None,
        ddl: None,
    };
    (profile, secrets)
}

fn dump_options() -> DumpOptions {
    DumpOptions::mysql(&["shop"], "out.sql").expect("one database")
}

fn table(name: &str) -> TableId {
    TableId {
        schema: "shop".to_owned(),
        table: name.to_owned(),
    }
}

#[test]
fn dump_command_line() {
    let (profile, _) = profile();
    let command = dump_command(&profile.config, &dump_options(), Some(Path::new("o.cnf")));
    assert_eq!(
        command.shown(),
        format!(
            "mysqldump --defaults-file=o.cnf {CONNECTION} --verbose --single-transaction \
             --triggers --routines --events --hex-blob --no-tablespaces --set-gtid-purged=OFF \
             --result-file=out.sql -- shop"
        )
    );
}

#[test]
fn the_choice_of_tables_and_databases_ends_the_command_line() {
    let (profile, _) = profile();
    let mut options = dump_options();
    options.tables = vec![table("orders"), table("-t")];
    let shown = dump_command(&profile.config, &options, None).shown();
    assert!(shown.ends_with(" -- shop orders -t"), "{shown}");
    assert!(!shown.contains("--routines") && !shown.contains("--events"));

    let options = DumpOptions::mysql(&["shop", "crm"], "out.sql").expect("two databases");
    let shown = dump_command(&profile.config, &options, None).shown();
    assert!(shown.ends_with(" --databases -- shop crm"), "{shown}");
}

#[test]
fn a_mariadb_server_or_tool_changes_the_options() {
    let (mut profile, _) = profile();
    profile.config.engine = Engine::MariaDb;
    let mut options = dump_options();
    options.tool = "/no/such/mysqldump".into();
    let shown = command_line(&profile, &options).expect("MariaDB is dumped");
    assert!(shown.contains("--ssl-mode=DISABLED"), "{shown}");
    assert!(shown.contains("--column-statistics=0"), "{shown}");

    options.tool = "/no/such/mariadb-dump".into();
    let shown = command_line(&profile, &options).expect("MariaDB is dumped");
    assert!(shown.contains("--skip-ssl"), "{shown}");
    for of_mysql in ["ssl-mode", "server-public-key", "gtid", "column-statistics"] {
        assert!(!shown.contains(of_mysql), "{shown}");
    }
}

#[test]
fn a_script_is_restored_into_mariadb_with_either_tool() {
    let (mut profile, _) = profile();
    profile.config.engine = Engine::MariaDb;
    let mut options = RestoreOptions::mysql("copy", "in.sql");
    for (tool, tls) in [("mysql", "--ssl-mode=DISABLED"), ("mariadb", "--skip-ssl")] {
        options.tool = Path::new("/no/such").join(tool);
        let shown = restore_command_line(&profile, &options).expect("MariaDB is restored");
        assert!(shown.contains(tls), "{shown}");
    }
}

#[test]
fn restore_command_line_reads_the_file_as_input() {
    let (profile, _) = profile();
    let options = RestoreOptions::mysql("copy", "my dumps/in.sql");
    let command = restore_command(&profile.config, &options, Some(Path::new("o.cnf")));
    assert_eq!(
        command.shown(),
        format!(
            "mysql --defaults-file=o.cnf {CONNECTION} --binary-mode --local-infile=0 --comments \
             --database=copy < 'my dumps/in.sql'"
        )
    );
}

#[test]
fn a_property_without_an_option_is_left_out() {
    let (mut profile, _) = profile();
    profile.config.properties = [("connect_timeout", "3"), ("time_zone", "UTC")]
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .into();
    let dump = dump_command(&profile.config, &dump_options(), None);
    assert_eq!(dump.left_out, ["connect_timeout", "time_zone"]);
    assert!(!dump.shown().contains("timeout"), "{}", dump.shown());

    let options = RestoreOptions::mysql("copy", "in.sql");
    let restore = restore_command(&profile.config, &options, None);
    assert_eq!(restore.left_out, ["time_zone"]);
    assert!(restore.shown().contains("--connect-timeout=3"));
}

#[test]
fn a_dump_needs_a_database_and_tables_need_only_one() {
    for databases in [&[][..], &[""][..]] {
        let result = DumpOptions::mysql(databases, "out.sql");
        assert!(matches!(result, Err(CoreError::NoDatabaseChosen)));
    }
    let (profile, _) = profile();
    let mut options = DumpOptions::mysql(&["shop", "crm"], "out.sql").expect("two databases");
    options.tables = vec![table("orders")];
    for databases in [vec!["shop", "crm"], vec!["crm"]] {
        options.schemas = databases.into_iter().map(str::to_owned).collect();
        let result = command_line(&profile, &options);
        assert!(matches!(result, Err(CoreError::UnsupportedOption { .. })));
    }
}

#[test]
fn the_password_is_quoted_in_the_option_file() {
    assert_eq!(
        contents(Some(PASSWORD)),
        "[client]\npassword=\"s3cret \\\"Pass\\\" \\\\ # ;\"\n"
    );
    assert_eq!(contents(None), "[client]\n");
}

#[test]
fn the_option_file_is_private_and_removed_when_dropped() {
    let file = PrivateFile::create("mysql.cnf", &contents(Some("x")))
        .expect("a writable temporary directory");
    let path = file.path.clone();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)
            .expect("written")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    drop(file);
    assert!(!path.exists());
}

#[test]
fn the_tools_take_no_password_from_the_environment() {
    let (profile, _) = profile();
    let command = dump_command(&profile.config, &dump_options(), None);
    let child = child(&command).expect("a dump reads no input");
    let envs: Vec<_> = child.as_std().get_envs().collect();
    assert!(envs.contains(&(OsStr::new("MYSQL_PWD"), None)));
    assert!(envs.contains(&(
        OsStr::new("MYSQL_TEST_LOGIN_FILE"),
        Some(OsStr::new(NO_FILE))
    )));
}

/// The option file a finished run was given.
fn option_file_of(run: &ToolRun) -> PathBuf {
    let (_, rest) = run
        .command_line
        .split_once("--defaults-file=")
        .expect("every run names its option file");
    rest.split(' ').next().unwrap_or(rest).into()
}

#[tokio::test]
async fn a_failed_tool_shows_no_password_and_leaves_no_option_file() {
    let (profile, secrets) = profile();
    let mut options = dump_options();
    // Cargo exists wherever tests run, and rejects mysqldump's arguments.
    options.tool = env!("CARGO").into();
    let Err(CoreError::ToolFailed(run)) = dump(&profile, &secrets, &options, &mut |_| {}).await
    else {
        panic!("a bad argument must fail");
    };
    assert_ne!(run.exit_code, Some(0));
    assert!(!run.to_string().contains("s3cret"));
    assert!(!option_file_of(&run).exists());
}

#[tokio::test]
async fn what_mysql_cannot_honour_starts_no_tool() {
    let (profile, secrets) = profile();
    let mut tunneled = profile.clone();
    tunneled.ssh = Some(
        SshConfig {
            host: "bastion".to_owned(),
            port: 22,
            user: "tunnel".to_owned(),
            auth: SshAuth::KeyFile("id_ed25519".into()),
            known_hosts: "known_hosts".into(),
        }
        .into(),
    );
    let mut encrypted = profile.clone();
    encrypted.config.ssl_mode = SslMode::Require;
    let mut options = dump_options();
    options.tool = "no-such-mysqldump".into();
    for profile in [tunneled, encrypted] {
        let result = dump(&profile, &secrets, &options, &mut |_| {}).await;
        assert!(
            matches!(result, Err(CoreError::Driver(ref err)) if err.kind == ErrorKind::Unsupported)
        );
    }
    let of_postgres: [fn(&mut DumpOptions); 4] = [
        |options| options.format = DumpFormat::Custom,
        |options| options.drop_first = true,
        |options| options.create_database = true,
        |options| options.data_only = true,
    ];
    for ask in of_postgres {
        let mut options = options.clone();
        ask(&mut options);
        let result = dump(&profile, &secrets, &options, &mut |_| {}).await;
        assert!(matches!(result, Err(CoreError::UnsupportedOption { .. })));
    }
    let of_postgres: [fn(&mut RestoreOptions); 3] = [
        |options| options.format = DumpFormat::Custom,
        |options| options.drop_first = true,
        |options| options.single_transaction = true,
    ];
    for ask in of_postgres {
        let mut options = RestoreOptions::mysql("copy", "in.sql");
        ask(&mut options);
        let result = restore(&profile, &secrets, &options, &mut |_| {}).await;
        assert!(matches!(result, Err(CoreError::UnsupportedOption { .. })));
    }
}

#[tokio::test]
async fn a_read_only_connection_refuses_to_restore() {
    let (mut profile, secrets) = profile();
    profile.config.read_only = true;
    let options = RestoreOptions::mysql("copy", "in.sql");
    let result = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(matches!(result, Err(CoreError::ReadOnly(ref shown)) if shown.starts_with("mysql ")));
}

#[tokio::test]
async fn a_script_that_changed_since_it_was_read_starts_no_mysql() {
    let (profile, secrets) = profile();
    let file = std::env::temp_dir().join(format!("df-use-{}.sql", std::process::id()));
    std::fs::write(&file, "use a;\n").expect("a writable folder");
    let mut options = RestoreOptions::mysql("copy", &file);
    options.tool = "no-such-mysql".into();
    let script = read_script(Engine::MySql, &options).await;
    options.script = script.expect("it is read");
    let same = restore(&profile, &secrets, &options, &mut |_| {}).await;
    assert!(matches!(same, Err(CoreError::ToolNotStarted { .. })));

    std::fs::write(&file, "use other;\n").expect("a writable folder");
    let changed = restore(&profile, &secrets, &options, &mut |_| {}).await;
    std::fs::remove_file(&file).expect("it was written");
    assert!(matches!(changed, Err(CoreError::ScriptChanged(_))));
}
