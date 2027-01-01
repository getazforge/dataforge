//! The table designer's scripts on a real SQLite file. The tests set up what the cases
//! `SCH-001-create-table-sqlite` and `SCH-002-modify-table-sqlite` do.

use df_core::{
    Column, Constraint, ForeignKey, Identity, Index, Part, ScriptConfirmation, TableChange,
    TableDesign, TableDraft, TableKey,
};
use df_driver_api::{Engine, Session};

use super::{Database, row};
use crate::design::Design;

fn column(name: &str, data_type: &str, not_null: bool) -> Column {
    Column {
        name: name.to_owned(),
        data_type: data_type.to_owned(),
        not_null,
    }
}

#[tokio::test]
async fn creates_the_table_with_its_keys_index_and_check() {
    let mut db = Database::create(
        "create-table-sqlite",
        &["create table cf_parent (id integer primary key)"],
    )
    .await;
    let design = TableDesign {
        schema: "main".to_owned(),
        table: "cf_child".to_owned(),
        columns: vec![
            column("id", "integer", true),
            column("parent_id", "integer", true),
            column("qty", "integer", false),
        ],
        primary_key: TableKey::unnamed(vec!["id".to_owned()]),
        unique_keys: Vec::new(),
        foreign_keys: vec![ForeignKey {
            columns: vec!["parent_id".to_owned()],
            ref_schema: "main".to_owned(),
            ref_table: "cf_parent".to_owned(),
            ref_columns: vec!["id".to_owned()],
            ..ForeignKey::default()
        }],
        indexes: vec![Index {
            name: "cf_child_parent_idx".to_owned(),
            columns: vec!["parent_id".to_owned()],
            unique: false,
        }],
        checks: vec!["qty >= 0".to_owned()],
        constraints: Vec::new(),
    };

    let confirmation = ScriptConfirmation::create_table(Engine::Sqlite, &design).unwrap();
    db.run(confirmation).await;

    assert_eq!(
        db.rows("select count(*) from pragma_table_info('cf_child')")
            .await,
        [row(&["3"])]
    );
    assert_eq!(
        db.rows(r#"select "table", "from", "to" from pragma_foreign_key_list('cf_child')"#)
            .await,
        [row(&["cf_parent", "parent_id", "id"])]
    );
    assert_eq!(
        db.rows(
            "select name from sqlite_master where type = 'index' and tbl_name = 'cf_child' \
             and name not like 'sqlite_%'"
        )
        .await,
        [row(&["cf_child_parent_idx"])]
    );
    let refused = db
        .oracle
        .execute("insert into cf_child values (1, 1, -5)", 100)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("CHECK"), "{refused}");
    db.remove();
}

#[tokio::test]
async fn renames_adds_and_drops_a_column_keeping_the_data() {
    let mut db = Database::create(
        "modify-table-sqlite",
        &[
            "create table cf_alt (id integer primary key, old_name text, gone text)",
            "insert into cf_alt values (1, 'a', 'x')",
        ],
    )
    .await;
    let changes = [
        TableChange::RenameColumn {
            name: "old_name".to_owned(),
            new_name: "new_name".to_owned(),
        },
        TableChange::AddColumn(column("added", "text", false)),
        TableChange::DropColumn {
            name: "gone".to_owned(),
        },
    ];

    let confirmation =
        ScriptConfirmation::modify_table(Engine::Sqlite, "main", "cf_alt", &changes).unwrap();
    db.run(confirmation).await;

    assert_eq!(
        db.rows("select name from pragma_table_info('cf_alt') order by cid")
            .await,
        [row(&["id"]), row(&["new_name"]), row(&["added"])]
    );
    assert_eq!(
        db.rows("select id, new_name from cf_alt").await,
        [row(&["1", "a"])]
    );
    db.remove();
}

#[tokio::test]
async fn creates_and_alters_a_table_named_with_sqlite_keywords() {
    let mut db = Database::create(
        "keyword-names-sqlite",
        &[r#"create table "transaction" (id integer primary key)"#],
    )
    .await;
    let design = TableDesign {
        schema: "main".to_owned(),
        table: "index".to_owned(),
        columns: vec![
            column("set", "integer", true),
            column("unique\"d", "integer", false),
            column("parent", "integer", false),
        ],
        primary_key: TableKey::unnamed(vec!["set".to_owned()]),
        unique_keys: Vec::new(),
        foreign_keys: vec![ForeignKey {
            columns: vec!["parent".to_owned()],
            ref_schema: "main".to_owned(),
            ref_table: "transaction".to_owned(),
            ref_columns: vec!["id".to_owned()],
            ..ForeignKey::default()
        }],
        indexes: vec![Index {
            name: "add".to_owned(),
            columns: vec!["set".to_owned()],
            unique: false,
        }],
        checks: Vec::new(),
        constraints: vec![Constraint {
            name: "commit".to_owned(),
            definition: r#"unique ("unique""d")"#.to_owned(),
        }],
    };

    let confirmation = ScriptConfirmation::create_table(Engine::Sqlite, &design).unwrap();
    db.run(confirmation).await;

    let changes = [
        TableChange::RenameColumn {
            name: "parent".to_owned(),
            new_name: "references".to_owned(),
        },
        TableChange::AddColumn(column("drop", "text", false)),
        TableChange::AddColumn(column("gone", "text", false)),
        TableChange::DropColumn {
            name: "gone".to_owned(),
        },
    ];
    let confirmation =
        ScriptConfirmation::modify_table(Engine::Sqlite, "main", "index", &changes).unwrap();
    db.run(confirmation).await;

    assert_eq!(
        db.rows(r#"select name, "notnull", pk from pragma_table_info('index') order by cid"#)
            .await,
        [
            row(&["set", "1", "1"]),
            row(&["unique\"d", "0", "0"]),
            row(&["references", "0", "0"]),
            row(&["drop", "0", "0"]),
        ]
    );
    assert_eq!(
        db.rows(r#"select "table", "from", "to" from pragma_foreign_key_list('index')"#)
            .await,
        [row(&["transaction", "references", "id"])]
    );
    assert_eq!(
        db.rows(
            "select name from sqlite_master where type = 'index' and tbl_name = 'index' \
             and name not like 'sqlite_%'"
        )
        .await,
        [row(&["add"])]
    );
    // The index SQLite makes for the unique constraint; the integer primary key is the rowid.
    assert_eq!(
        db.rows(
            "select i.name from pragma_index_list('index') l, pragma_index_info(l.name) i \
             where l.origin = 'u'"
        )
        .await,
        [row(&["unique\"d"])]
    );
    db.remove();
}

/// SQLite changes a table's columns and indexes through its draft, and nothing else.
#[tokio::test]
async fn a_table_takes_the_changes_of_its_draft_that_sqlite_can_make() {
    let mut db = Database::create(
        "design",
        &[
            "create table t (id integer primary key, n integer default 1, gone text)",
            "create index by_n on t (n)",
        ],
    )
    .await;
    let definition = db.oracle.table_definition("main", "t").await.unwrap();
    let mut draft = TableDraft::of_table(Engine::Sqlite, "main", "t", definition.unwrap()).unwrap();
    let n = draft.columns[1].id;
    draft.remove(Part::Column, 2);
    draft.remove(Part::Index, 0);
    let index = draft.add(Part::Index);
    draft.indexes[index].columns = vec![n];
    draft.indexes[index].unique = true;
    draft.columns[1].name = "m".to_owned();

    db.run(draft.script(Engine::Sqlite).unwrap()).await;

    assert_eq!(
        db.rows("select name from pragma_table_info('t') order by cid")
            .await,
        [row(&["id"]), row(&["m"])]
    );
    assert_eq!(
        db.rows("select name, \"unique\" from pragma_index_list('t')")
            .await,
        [row(&["t_m_idx", "1"])]
    );
    draft.columns[1].not_null = true;
    let refused = draft.script(Engine::Sqlite).expect_err("refused");
    assert!(refused.to_string().contains("not null"), "{refused}");
    db.remove();
}

#[tokio::test]
async fn a_removed_column_takes_its_expression_index() {
    let mut db = Database::create(
        "design-index",
        &[
            "create table t (id integer primary key, name text)",
            "create index by_name on t (lower(name))",
        ],
    )
    .await;
    let design = Design {
        engine: Engine::Sqlite,
        catalog: &mut db.oracle,
        tab: &mut db.tab,
        schema: "main",
        parent: "t",
        table: "t",
    };
    design.remove_an_indexed_column().await;
    db.remove();
}

#[tokio::test]
async fn an_autoincrement_key_is_created_and_read() {
    let mut db = Database::create("design-autoincrement", &[]).await;
    let mut draft = TableDraft::new("main");
    draft.name = "t".to_owned();
    draft.columns[0].name = "id".to_owned();
    draft.columns[0].data_type = "integer".to_owned();
    draft.set_in_primary_key(draft.columns[0].id, true);
    draft.set_identity(Engine::Sqlite, 0, Some(Identity::default()));

    db.run(draft.script(Engine::Sqlite).unwrap()).await;

    let definition = db.oracle.table_definition("main", "t").await.unwrap();
    let draft = TableDraft::of_table(Engine::Sqlite, "main", "t", definition.unwrap()).unwrap();
    assert!(draft.has_identity(Engine::Sqlite, &draft.columns[0]));
    assert_eq!(draft.changes(Engine::Sqlite), []);
    assert_eq!(
        db.rows("select count(*) from sqlite_master where name = 'sqlite_sequence'")
            .await,
        [row(&["1"])]
    );
    db.remove();
}
