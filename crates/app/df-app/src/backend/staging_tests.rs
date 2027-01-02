//! The pending changes of a table of a throwaway SQLite file, through the real core.

use std::path::Path;
use std::sync::Arc;

use df_core::ConnectionProfile;
use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use df_core::grid::Staged;
use df_driver_api::{ConnectionConfig, Engine, SslMode};
use forge_secrets::MemoryStore;

use super::{
    ActiveSource, Changed, Core, Opener, Original, Page, PasteAt, PasteRow, Pasted, Place, RowAt,
    Staging, SubmitFrom, Submitted, TableRows,
};
use crate::workspace::tests::Folder;

/// A core on a new database holding `t (id, name, mood)` with the rows of `ann` and
/// `bob`, and that table open.
async fn open(folder: &Folder) -> (Core, Page) {
    open_with(
        folder,
        "id integer primary key, name text, mood text default 'ok'",
    )
    .await
}

/// [`open`] with these columns for `t`.
async fn open_with(folder: &Folder, columns: &str) -> (Core, Page) {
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
                properties: Vec::new(),
                trusted_certificate: None,
            },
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
        store: Arc::new(store),
        saved,
    });
    let mut session = core
        .session(Opener::Explorer)
        .await
        .expect("the file opens");
    for sql in [
        format!("create table t ({columns})"),
        "insert into t values (1, 'ann', 'sad'), (2, 'bob', 'ok')".to_owned(),
    ] {
        session.execute(&sql, 0).await.expect("valid SQL");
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

fn from(changed: &[u64]) -> SubmitFrom {
    SubmitFrom {
        first_row: 0,
        changed: changed.to_vec(),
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
        value: Some(value.to_owned()).into(),
    };
    stage(core, set).await
}

fn names(page: &Page) -> Vec<String> {
    let inserted = page.inserted.iter();
    let name = |row: &[(String, Staged)]| {
        let name = row.iter().find(|(column, _)| column == "name");
        name.and_then(|(_, value)| value.value().clone())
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

    let submitted = core.submit(from(&[])).await.expect("the rows are inserted");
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
async fn typing_into_a_new_row_keeps_it_before_a_later_deletion() {
    let folder = Folder::new("staging-order");
    let (core, page) = open(&folder).await;
    stage(&core, Staging::AddRow).await;
    stage(&core, Staging::Delete(at(&page, 0))).await;

    set_new(&core, 0, "name", "cat").await;

    let preview = core.preview().await.expect("a table is open");
    let verbs: Vec<_> = preview
        .iter()
        .filter_map(|dml| dml.sql.split(' ').next())
        .collect();
    assert_eq!(verbs, ["insert", "delete"]);
}

#[tokio::test]
async fn reverting_a_cell_keeps_the_other_cells_of_its_row() {
    let folder = Folder::new("staging-revert");
    let (core, page) = open(&folder).await;
    for (column, value) in [("name", "amy"), ("mood", "ok")] {
        let edit = super::CellEdit {
            row: 0,
            column: column.to_owned(),
            value: Some(value.to_owned()).into(),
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
    assert_eq!(after.edits, [(0, 2, Some("ok".to_owned()).into())]);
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

/// The new rows as `column=value`, in the order they were added.
fn new_values(page: &Page) -> Vec<String> {
    let value = |(column, value): &(String, Staged)| {
        format!("{column}={}", value.value().as_deref().unwrap_or("NULL"))
    };
    let rows = page.inserted.iter();
    rows.map(|row| row.iter().map(value).collect::<Vec<_>>().join(" "))
        .collect()
}

#[tokio::test]
async fn a_clone_holds_what_the_row_shows_but_its_key() {
    let folder = Folder::new("staging-clone");
    let (core, page) = open(&folder).await;
    let edit = super::CellEdit {
        row: 0,
        column: "name".to_owned(),
        value: Some("amy".to_owned()).into(),
        shown: page.window.rows[0].clone(),
    };
    core.edit_cell(edit).await.expect("the cell is edited");
    stage(&core, Staging::Delete(at(&page, 1))).await;

    stage(&core, Staging::Clone(Original::Held(at(&page, 0)))).await;
    // A deleted row is cloned as the server holds it.
    stage(&core, Staging::Clone(Original::Held(at(&page, 1)))).await;
    // A new row's typed values are copied, but a key typed into it is not.
    set_new(&core, 0, "id", "9").await;
    let cloned = stage(&core, Staging::Clone(Original::New(0))).await;

    assert_eq!(
        new_values(&cloned),
        [
            "name=amy mood=sad id=9",
            "name=bob mood=ok",
            "name=amy mood=sad"
        ]
    );
    let mut stale = at(&page, 0);
    stale.shown[1] = Some("eve".to_owned());
    let refused = core.stage(Staging::Clone(Original::Held(stale))).await;
    assert!(matches!(refused, Ok(Changed::Moved(_))), "{refused:?}");
}

#[tokio::test]
async fn a_clone_of_a_row_of_a_keyless_table_copies_every_value() {
    let folder = Folder::new("staging-clone-keyless");
    let (core, page) = open_with(&folder, "id integer, name text, mood text").await;

    let cloned = stage(&core, Staging::Clone(Original::Held(at(&page, 1)))).await;

    assert_eq!(new_values(&cloned), ["id=2 name=bob mood=ok"]);
}

#[tokio::test]
async fn a_refused_submit_says_which_row_it_stopped_at() {
    let folder = Folder::new("staging-refused");
    let (core, _) = open_with(
        &folder,
        "id integer primary key, name text not null, mood text",
    )
    .await;
    // Each row is on a page of its own.
    let rows = TableRows {
        schema: "main".to_owned(),
        table: "t".to_owned(),
        ..TableRows::default()
    };
    core.resize_pages(1, &rows).await.expect("the table opens");
    for (row, name) in [(0, Some("amy")), (1, None)] {
        let page = core.goto_row(row + 1).await.expect("the row is there");
        let edit = super::CellEdit {
            row,
            column: "name".to_owned(),
            value: name.map(str::to_owned).into(),
            shown: page.window.rows[0].clone(),
        };
        core.edit_cell(edit).await.expect("the cell is edited");
    }

    let failed = |submitted| match submitted {
        Ok(Submitted::Refused(failure)) => failure,
        other => panic!("expected a refusal, got {other:?}"),
    };
    let failure = failed(core.submit(from(&[0, 1])).await);
    assert_eq!(failure.row, Some(Place::Held(1)));
    assert!(failure.message.contains("NOT NULL"), "{}", failure.message);

    let page = core.goto_row(2).await.expect("the row is there");
    let revert = Staging::Revert {
        at: RowAt {
            row: 1,
            shown: page.window.rows[0].clone(),
        },
        column: None,
    };
    stage(&core, revert).await;
    stage(&core, Staging::AddRow).await;
    let failure = failed(core.submit(from(&[0])).await);
    assert_eq!(failure.row, Some(Place::New(0)));
}

fn paste_row(at: PasteAt, number: usize, column: &str, value: &str) -> PasteRow {
    PasteRow {
        at,
        number,
        cells: vec![(column.to_owned(), Some(value.to_owned()).into())],
    }
}

#[tokio::test]
async fn a_paste_is_pending_as_a_whole_or_not_at_all() {
    let folder = Folder::new("staging-paste");
    let (core, page) = open(&folder).await;
    stage(&core, Staging::AddRow).await;

    let rows = vec![
        paste_row(PasteAt::Held(at(&page, 0)), 1, "name", "amy"),
        paste_row(PasteAt::New(0), 3, "nothing", "x"),
    ];
    let Pasted::Refused { row, column, .. } = core.paste(rows).await.expect("an answer") else {
        panic!("expected a refusal");
    };
    assert_eq!((row, column.as_str()), (3, "nothing"));
    assert_eq!(core.preview().await.expect("a preview").len(), 1);

    let mut stale = at(&page, 1);
    stale.shown[1] = Some("other".into());
    let rows = vec![
        paste_row(PasteAt::Held(at(&page, 0)), 1, "name", "amy"),
        paste_row(PasteAt::Held(stale), 2, "name", "ben"),
    ];
    assert!(matches!(core.paste(rows).await, Ok(Pasted::Moved(_))));
    assert_eq!(core.preview().await.expect("a preview").len(), 1);

    let rows = vec![
        paste_row(PasteAt::Held(at(&page, 0)), 1, "name", "amy"),
        paste_row(PasteAt::New(0), 3, "name", "cat"),
    ];
    let Ok(Pasted::Staged(staged)) = core.paste(rows).await else {
        panic!("expected the rows to be pending");
    };
    assert_eq!(
        (staged.pending, names(&staged)),
        (2, vec!["cat".to_owned()])
    );
}
