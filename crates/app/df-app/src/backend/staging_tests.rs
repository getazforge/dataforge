//! The pending changes of a table of a throwaway SQLite file, through the real core.

use std::path::Path;
use std::sync::Arc;

use df_core::ConnectionProfile;
use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::MemoryStore;

use super::{ActiveSource, Changed, Core, Page, RowAt, Staging, Submitted};
use crate::workspace::tests::Folder;

/// A core on a new database holding `t (id, name, mood)` with the rows of `ann` and
/// `bob`, and that table open.
async fn open(folder: &Folder) -> (Core, Page) {
    std::fs::create_dir_all(&folder.0).expect("the temp folder is writable");
    let database = folder.0.join("rows.db");
    std::fs::write(&database, []).expect("the folder is writable");
    let saved = SavedProfile {
        profile: ConnectionProfile {
            config: ConnectionConfig {
                name: "file".to_owned(),
                engine: Engine::Sqlite,
                host: String::new(),
                host_addr: None,
                port: 0,
                database: database.display().to_string(),
                user: None,
                read_only: false,
                ssl_mode: SslMode::Disable,
            },
            password: None,
            application_name: None,
            ssh: None,
        },
        storage: PasswordStorage::Session,
    };
    let store = ProfileStore::new(Path::new("unused"), Arc::new(MemoryStore::default()));
    let core = Core::new(ActiveSource { store, saved });
    let mut session = core.session().await.expect("the file opens");
    for sql in [
        "create table t (id integer primary key, name text, mood text default 'ok')",
        "insert into t values (1, 'ann', 'sad'), (2, 'bob', 'ok')",
    ] {
        session.execute(sql, 0).await.expect("valid SQL");
    }
    let page = core.open_table("main", "t").await.expect("the table opens");
    (core, page)
}

fn at(page: &Page, row: usize) -> RowAt {
    RowAt {
        row: row as u64,
        shown: page.window.rows[row].clone(),
    }
}

async fn stage(core: &Core, staging: Staging) -> Page {
    match core.stage(staging).await.expect("the change is taken") {
        Changed::Done(page) => page,
        Changed::Moved(_) => panic!("nothing else changes the table"),
    }
}

async fn set_new(core: &Core, row: usize, column: &str, value: &str) -> Page {
    let set = Staging::SetNew {
        row,
        column: column.to_owned(),
        value: Some(value.to_owned()),
    };
    stage(core, set).await
}

fn names(page: &Page) -> Vec<String> {
    let inserted = page.inserted.iter();
    let name = |row: &[(String, Option<String>)]| {
        let name = row.iter().find(|(column, _)| column == "name");
        name.and_then(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    inserted.map(|row| name(row)).collect()
}

#[tokio::test]
async fn new_rows_keep_their_order_when_one_of_them_changes() {
    let folder = Folder::new("staging-new");
    let (core, _) = open(&folder).await;
    for row in 0..3 {
        stage(&core, Staging::AddRow).await;
        set_new(&core, row, "name", ["cat", "dan", "eve"][row]).await;
    }

    let page = set_new(&core, 0, "name", "cleo").await;

    assert_eq!(names(&page), ["cleo", "dan", "eve"]);
    assert_eq!(page.pending, 3);

    let page = stage(&core, Staging::DropNew(1)).await;
    assert_eq!(names(&page), ["cleo", "eve"]);

    let submitted = core.submit(0).await.expect("the rows are inserted");
    let Submitted::Reloaded(page) = submitted else {
        panic!("expected the rows to be read again");
    };
    let row = |id: &str, name: &str, mood: &str| {
        [id, name, mood]
            .map(|value| Some(value.to_owned()))
            .to_vec()
    };
    // The columns left untouched took their defaults, `id` in the order of the rows.
    assert_eq!(
        page.window.rows[2..],
        [row("3", "cleo", "ok"), row("4", "eve", "ok")]
    );
}

#[tokio::test]
async fn reverting_a_cell_keeps_the_other_cells_of_its_row() {
    let folder = Folder::new("staging-revert");
    let (core, page) = open(&folder).await;
    for (column, value) in [("name", "amy"), ("mood", "ok")] {
        let edit = super::CellEdit {
            row: 0,
            column: column.to_owned(),
            value: Some(value.to_owned()),
            shown: page.window.rows[0].clone(),
        };
        core.edit_cell(edit).await.expect("the cell is edited");
    }
    let revert = |column: &str| Staging::Revert {
        at: at(&page, 0),
        column: Some(column.to_owned()),
    };

    // A cell without a change has nothing to revert.
    assert_eq!(stage(&core, revert("id")).await.edits.len(), 2);

    let after = stage(&core, revert("name")).await;
    assert_eq!(after.edits, [(0, 2, Some("ok".to_owned()))]);
    assert_eq!(after.pending, 1);

    let after = stage(&core, revert("mood")).await;
    assert_eq!((after.pending, after.edits.len()), (0, 0));
}

#[tokio::test]
async fn a_deletion_is_marked_and_reverted_alone() {
    let folder = Folder::new("staging-delete");
    let (core, page) = open(&folder).await;
    stage(&core, Staging::Delete(at(&page, 0))).await;
    let marked = stage(&core, Staging::Delete(at(&page, 1))).await;
    assert_eq!(marked.deleted, [0, 1]);
    assert_eq!(core.preview().await.expect("a table is open").len(), 2);

    let revert = Staging::Revert {
        at: at(&page, 0),
        column: None,
    };
    assert_eq!(stage(&core, revert).await.deleted, [1]);

    let mut stale = at(&page, 0);
    stale.shown[1] = Some("eve".to_owned());
    let refused = core.stage(Staging::Delete(stale)).await;
    assert!(matches!(refused, Ok(Changed::Moved(_))), "{refused:?}");
}
