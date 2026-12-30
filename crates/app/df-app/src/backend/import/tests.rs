use std::path::Path;

use df_core::ConnectionProfile;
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
    let mut session = core.session().await.expect("the file opens");
    let table = "create table t (id integer primary key, name text)";
    session.execute(table, 0).await.expect("valid SQL");
    core
}

async fn names(core: &Core) -> Vec<Option<String>> {
    let mut session = core.session().await.expect("the file opens");
    let read = session.execute("select name from t order by id", 9).await;
    let Ok(ExecOutcome::Rows(set)) = read else {
        panic!("expected rows, got {read:?}");
    };
    set.rows.into_iter().map(|mut row| row.remove(0)).collect()
}

#[tokio::test]
async fn a_file_is_added_whole_or_not_at_all() {
    let folder = Folder::new("import-rows");
    let core = core(&folder).await;
    let path = folder.0.join("rows.csv");
    let import = || Import {
        table: TableId {
            schema: "main".into(),
            table: "t".into(),
        },
        path: path.clone(),
        format: Format::Csv,
        header: true,
        columns: vec![Some("id".into()), Some("name".into())],
        cancel: Arc::default(),
    };

    std::fs::write(&path, "id,name\n1,ann\n2,bob\n").expect("the file is written");
    assert_eq!(core.import_table(import()).await.expect("imported"), 2);
    let two = [Some("ann".to_owned()), Some("bob".to_owned())];
    assert_eq!(names(&core).await, two);

    std::fs::write(&path, "id,name\n3,cat\n2,dan\n").expect("the file is written");
    let refused = core.import_table(import()).await.expect_err("2 is taken");
    assert!(refused.to_string().contains("UNIQUE"), "{refused}");
    assert_eq!(names(&core).await, two);
}
