use std::path::Path;

use df_core::ConnectionProfile;
use df_core::Field;
use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, SslMode};
use forge_secrets::MemoryStore;

use super::*;
use crate::backend::ActiveSource;
use crate::workspace::tests::Folder;

/// A core on a new SQLite file with the empty table `t (id, name)`.
async fn core(folder: &Folder) -> Core {
    std::fs::create_dir_all(&folder.0).expect("the temp folder is writable");
    let database = folder.0.join("rows.db");
    std::fs::write(&database, []).expect("the folder is writable");
    let config = ConnectionConfig {
        name: "file".to_owned(),
        engine: Engine::Sqlite,
        host: String::new(),
        host_addr: None,
        port: 0,
        database: database.display().to_string(),
        user: None,
        read_only: false,
        ssl_mode: SslMode::Disable,
        properties: Default::default(),
        trusted_certificate: None,
    };
    let saved = SavedProfile {
        profile: ConnectionProfile {
            config,
            password: None,
            application_name: None,
            ssh: None,
            ddl: None,
        },
        storage: PasswordStorage::Session,
        ai_access: Default::default(),
    };
    let store = ProfileStore::new(Path::new("unused"), Arc::new(MemoryStore::default()));
    let core = Core::new(ActiveSource {
        store: store.into(),
        saved,
    });
    let mut session = core
        .session(Opener::Explorer)
        .await
        .expect("the file opens");
    let table = "create table t (id integer primary key, name text)";
    session.execute(table, 0).await.expect("valid SQL");
    core
}

const NAMES: &str = "select name from t order by id";

async fn read(core: &Core, sql: &str) -> Vec<Option<String>> {
    let mut session = core
        .session(Opener::Explorer)
        .await
        .expect("the file opens");
    let read = session.execute(sql, 9).await;
    let Ok(ExecOutcome::Rows(set)) = read else {
        panic!("expected rows, got {read:?}");
    };
    set.rows.into_iter().map(|mut row| row.remove(0)).collect()
}

#[tokio::test]
async fn a_file_is_added_whole_or_not_at_all_unless_refused_rows_are_skipped() {
    let folder = Folder::new("import-rows");
    let core = core(&folder).await;
    let path = folder.0.join("rows.csv");
    let import = |on_error| Import {
        table: TableId {
            schema: "main".into(),
            table: "t".into(),
        },
        path: path.clone(),
        format: Format::Csv,
        header: true,
        columns: vec![Some("id".into()), Some("name".into())],
        create: None,
        on_error,
        cancel: Arc::default(),
        started: oneshot::channel().0,
    };

    std::fs::write(&path, "id,name\n1,ann\n2,bob\n").expect("the file is written");
    let report = core.import_table(import(OnError::Abort)).await;
    assert_eq!(report.expect("imported").imported, 2);
    let two = [Some("ann".to_owned()), Some("bob".to_owned())];
    assert_eq!(read(&core, NAMES).await, two);

    std::fs::write(&path, "id,name\n3,cat\n2,dan\n").expect("the file is written");
    let refused = core.import_table(import(OnError::Abort)).await;
    let refused = refused.expect_err("2 is taken");
    assert!(refused.to_string().contains("UNIQUE"), "{refused}");
    assert_eq!(read(&core, NAMES).await, two);

    let report = core.import_table(import(OnError::SkipAndReport)).await;
    let report = report.expect("the other row is imported");
    assert_eq!((report.imported, report.rejected[0].line), (1, 3));
    let three = ["ann", "bob", "cat"].map(|name| Some(name.to_owned()));
    assert_eq!(read(&core, NAMES).await, three);
}

#[tokio::test]
async fn a_refused_table_says_which_field_and_a_failed_import_leaves_none() {
    let folder = Folder::new("import-new-table");
    let core = core(&folder).await;
    let path = folder.0.join("rows.csv");
    let import = |table: &str, data_type: &str| {
        let mut draft = TableDraft::new("main");
        draft.name = table.to_owned();
        draft.columns[0].name = "code".to_owned();
        draft.columns[0].data_type = data_type.to_owned();
        let (started, starting) = oneshot::channel();
        let import = Import {
            table: TableId {
                schema: "main".into(),
                table: table.into(),
            },
            path: path.clone(),
            format: Format::Csv,
            header: true,
            create: Some(Box::new(draft)),
            columns: vec![Some("code".into())],
            on_error: OnError::Abort,
            cancel: Arc::default(),
            started,
        };
        (import, starting)
    };
    std::fs::write(&path, "code\n007\n").expect("the file is written");

    for (table, data_type, field) in [
        ("t", "text", Field::Name),
        ("made", "text text((", Field::Type),
    ] {
        let (sent, starting) = import(table, data_type);
        assert!(core.import_table(sent).await.is_err(), "{table}");
        let refused = starting.await.expect("it is told");
        assert_eq!(refused.expect_err("it is refused").0.field, field);
    }

    std::fs::write(&path, "code\n007\n8,9\n").expect("the file is written");
    let (sent, starting) = import("made", "text");
    assert!(core.import_table(sent).await.is_err(), "8 has a 9 too many");
    assert_eq!(starting.await, Ok(Ok(())), "the table was there");
    let tables = "select name from sqlite_schema where type = 'table'";
    assert_eq!(read(&core, tables).await, [Some("t".to_owned())]);

    std::fs::write(&path, "code\n007\n").expect("the file is written");
    let (sent, _) = import("made", "text");
    let report = core.import_table(sent).await.expect("imported");
    assert_eq!(report.imported, 1);
    let codes = read(&core, "select code from made").await;
    assert_eq!(codes, [Some("007".to_owned())]);
}
