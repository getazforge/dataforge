//! The database tree's table actions on a real SQLite file. Also the script of a view, run
//! on the same file.

use df_core::{DbObject, ObjectAction, ObjectKind, documentation, view_ddl};
use df_driver_api::{Engine, Session};

use super::{Database, row};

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
