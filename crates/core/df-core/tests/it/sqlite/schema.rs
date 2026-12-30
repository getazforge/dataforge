//! The table designer's scripts and the database tree's table actions on a real SQLite
//! file. The designer's tests set up what the cases `SCH-001-create-table-sqlite` and
//! `SCH-002-modify-table-sqlite` do. Also the script of a view, run on the same file.

use std::fs;
use std::path::PathBuf;

use df_core::{
    Column, ConfirmAnswer, Constraint, DbObject, ForeignKey, Index, ObjectAction, ObjectKind, Part,
    QueryTab, ScriptConfirmation, TableChange, TableDesign, TableDraft, TxEnd, TxMode,
    documentation, view_ddl,
};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Row, Session, SslMode};
use df_driver_sqlite::{SqliteSession, connect};

use crate::design::Design;

/// A new database file in the build directory, with a query tab on it and a second
/// session that plays the oracle.
struct Database {
    dir: PathBuf,
    tab: QueryTab,
    oracle: SqliteSession,
}

impl Database {
    async fn create(name: &str, setup: &[&str]) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("test.db");
        fs::write(&file, []).unwrap();
        let config = ConnectionConfig {
            name: "test".to_owned(),
            engine: Engine::Sqlite,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: file.to_str().unwrap().to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
        };
        let mut oracle = connect(&config).await.unwrap();
        for statement in setup {
            oracle.execute(statement, 100).await.unwrap();
        }
        let session = Box::new(connect(&config).await.unwrap());
        let tab = QueryTab::new(session, &config, TxMode::Auto);
        Self { dir, tab, oracle }
    }

    /// Confirms the script and expects all of it to be committed.
    async fn run(&mut self, confirmation: ScriptConfirmation) {
        let run = confirmation
            .answer(ConfirmAnswer::Run, &mut self.tab)
            .await
            .unwrap();
        assert!(run.first_error().is_none(), "{:?}", run.first_error());
        assert!(matches!(run.transaction, Some(TxEnd::Committed)));
    }

    /// Confirms the action and expects the server to accept it.
    async fn act(&mut self, action: ObjectAction) {
        let confirmation = action.preview(Engine::Sqlite).unwrap();
        let result = confirmation
            .answer(ConfirmAnswer::Run, &mut self.tab)
            .await
            .unwrap();
        assert!(result.outcome.is_ok(), "{:?}", result.outcome);
    }

    async fn rows(&mut self, sql: &str) -> Vec<Row> {
        match self.oracle.execute(sql, 100).await.unwrap() {
            ExecOutcome::Rows(set) => set.rows,
            ExecOutcome::Command { .. } => Vec::new(),
        }
    }

    fn remove(self) {
        drop((self.tab, self.oracle));
        // Leftovers are in the build directory.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| Some(c.to_owned())).collect()
}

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
        primary_key: vec!["id".to_owned()],
        unique_keys: Vec::new(),
        foreign_keys: vec![ForeignKey {
            columns: vec!["parent_id".to_owned()],
            ref_schema: "main".to_owned(),
            ref_table: "cf_parent".to_owned(),
            ref_columns: vec!["id".to_owned()],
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
async fn truncates_renames_and_drops_a_table() {
    // `index` is a word SQLite reserves and PostgreSQL does not.
    let mut db = Database::create(
        "table-actions-sqlite",
        &[
            r#"create table "index" (id integer primary key)"#,
            r#"insert into "index" values (1), (2)"#,
        ],
    )
    .await;
    let schema = || "main".to_owned();
    let tables = "select name from sqlite_master where type = 'table'";

    db.act(ObjectAction::Truncate {
        schema: schema(),
        table: "index".to_owned(),
        restart_identity: false,
    })
    .await;
    assert_eq!(
        db.rows(r#"select count(*) from "index""#).await,
        [row(&["0"])]
    );

    let table = |name: &str| DbObject::Table {
        schema: schema(),
        name: name.to_owned(),
    };
    db.act(ObjectAction::Rename {
        object: table("index"),
        new_name: "set".to_owned(),
    })
    .await;
    assert_eq!(db.rows(tables).await, [row(&["set"])]);

    db.act(ObjectAction::Drop {
        object: table("set"),
        if_exists: false,
        cascade: false,
    })
    .await;
    assert!(db.rows(tables).await.is_empty());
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
        primary_key: vec!["set".to_owned()],
        unique_keys: Vec::new(),
        foreign_keys: vec![ForeignKey {
            columns: vec!["parent".to_owned()],
            ref_schema: "main".to_owned(),
            ref_table: "transaction".to_owned(),
            ref_columns: vec!["id".to_owned()],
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

#[tokio::test]
async fn the_script_creates_a_dropped_view_again() {
    let mut db = Database::create("view-ddl-sqlite", &["create table t (a, b)"]).await;
    let views = [
        "create view v as select a, b from t",
        "create view v ( x,[y = z], \"p\"\"q\" /* ) */ ) as select a, b, 1 from t;",
        "create view v as select a, b from t -- a note;",
        "create view v (x) as -- first\nselect a /* ; */ from t -- last\n",
    ];
    for create in views {
        db.rows(create).await;
        let described = db.oracle.describe_view("main", "v").await.unwrap();
        assert!(described.is_some(), "{create}");
        let columns = db.rows("select name from pragma_table_info('v')").await;
        let (engine, kind) = (Engine::Sqlite, ObjectKind::View);
        let script = view_ddl(engine, &mut db.oracle, "main", "v").await.unwrap();
        let shown =
            documentation::definition(engine, &mut db.oracle, "main", &kind, "v", None).await;
        assert_eq!(shown.unwrap(), script);

        db.rows("drop view v").await;
        db.rows(&script).await;

        let created = db.oracle.describe_view("main", "v").await.unwrap();
        assert_eq!(created, described, "{script}");
        let created = db.rows("select name from pragma_table_info('v')").await;
        assert_eq!(created, columns, "{script}");
        db.rows("drop view v").await;
    }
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
