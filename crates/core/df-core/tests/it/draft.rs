//! A table designed with defaults, comments, keys, an index and a check, created on each
//! real server. The variables are those of each engine's own tests.

use df_core::{ConfirmAnswer, DraftPair, Part, QueryTab, ReferentialAction, TableDraft, TxMode};
use df_driver_api::{ConnectionConfig, Engine, ExecOutcome, Session};

use crate::failed_commit::{pg, pg_config, sqlite, sqlite_config};
use crate::mssql::support as mssql;
use crate::mysql::support as mysql;
use crate::mysql::turn::shared_turn;

const PARENT: &str = "df_draft_parent";
const CHILD: &str = "df_draft_child";

/// `df_draft_child (id, parent_id, label)`, with something of everything.
fn draft(schema: &str, label_type: &str) -> TableDraft {
    let mut draft = TableDraft::new(schema);
    draft.name = CHILD.to_owned();
    draft.comment = "it's a child".to_owned();
    draft.add(Part::Column);
    draft.add(Part::Column);
    let typed = [("id", "int"), ("parent_id", "int"), ("label", label_type)];
    for (column, (name, data_type)) in draft.columns.iter_mut().zip(typed) {
        column.name = name.to_owned();
        column.data_type = data_type.to_owned();
        column.not_null = true;
    }
    draft.columns[2].default = "'none'".to_owned();
    draft.columns[2].comment = "shown to people".to_owned();
    let [id, parent, label] = [0, 1, 2].map(|at: usize| draft.columns[at].id);
    draft.set_in_primary_key(id, true);
    let unique = draft.add(Part::Key);
    draft.keys[unique].columns = vec![parent, label];
    let key = draft.add(Part::ForeignKey);
    draft.foreign_keys[key].ref_table = PARENT.to_owned();
    draft.foreign_keys[key].name = "df_draft_to_parent".to_owned();
    draft.foreign_keys[key].on_delete = Some(ReferentialAction::Cascade);
    draft.foreign_keys[key].pairs = vec![DraftPair {
        column: Some(parent),
        target: "id".to_owned(),
    }];
    let index = draft.add(Part::Index);
    draft.indexes[index].columns = vec![label];
    let check = draft.add(Part::Check);
    draft.checks[check].expression = "id > 0".to_owned();
    assert!(draft.problems().is_empty());
    draft
}

/// Runs the draft's script as the designer does.
async fn create(draft: &TableDraft, config: &ConnectionConfig, session: Box<dyn Session>) {
    let confirmation = draft.script(config.engine).expect("an SQL engine");
    let script = confirmation.script().to_owned();
    let mut tab = QueryTab::new(session, config, TxMode::Auto);
    let ran = confirmation
        .answer(ConfirmAnswer::Run, &mut tab)
        .await
        .expect("confirmed");
    assert!(ran.first_error().is_none(), "{script}: {:?}", ran.summary());
}

async fn execute(session: &mut dyn Session, sql: &str) -> ExecOutcome {
    let run = session.execute(sql, 10).await;
    run.unwrap_or_else(|error| panic!("`{sql}` failed: {error}"))
}

/// The values of the first row.
async fn row(session: &mut dyn Session, sql: &str) -> Vec<String> {
    match execute(session, sql).await {
        ExecOutcome::Rows(mut set) => set.rows.remove(0).into_iter().flatten().collect(),
        other => panic!("{other:?}"),
    }
}

/// Drops both tables, then creates the one the foreign key points at.
async fn prepare(session: &mut dyn Session, prefix: &str) {
    for table in [CHILD, PARENT] {
        execute(session, &format!("drop table if exists {prefix}{table}")).await;
    }
    let parent = format!("create table {prefix}{PARENT} (id int primary key)");
    execute(session, &parent).await;
}

async fn drop_both(session: &mut dyn Session, prefix: &str) {
    for table in [CHILD, PARENT] {
        execute(session, &format!("drop table {prefix}{table}")).await;
    }
}

#[tokio::test]
async fn postgres_creates_a_draft() {
    let Some((config, password)) = pg_config() else {
        return;
    };
    let mut other = pg(&config, &password).await;
    prepare(other.as_mut(), "public.").await;

    let session = pg(&config, &password).await;
    create(&draft("public", "text"), &config, session).await;

    let found = row(
        other.as_mut(),
        "select obj_description('public.df_draft_child'::regclass), \
         col_description('public.df_draft_child'::regclass, 3), \
         (select count(*) from pg_constraint where conrelid = 'public.df_draft_child'::regclass \
          and contype in ('p', 'u', 'f', 'c')), \
         (select count(*) from pg_indexes where indexname = 'df_draft_child_label_idx')",
    )
    .await;
    assert_eq!(found, ["it's a child", "shown to people", "4", "1"]);
    drop_both(other.as_mut(), "public.").await;
}

/// MySQL and MariaDB keep the comments and the default in what they would create again.
async fn mysql_creates_a_draft(engine: Engine) {
    let Some((config, password)) = mysql::server_of(engine, false) else {
        return;
    };
    let _turn = shared_turn().await;
    let connect = || async {
        let session = df_driver_mysql::connect(&config, Some(&password)).await;
        Box::new(session.expect("connects"))
    };
    let mut other = connect().await;
    prepare(other.as_mut(), "").await;

    create(
        &draft(&config.database, "varchar(20)"),
        &config,
        connect().await,
    )
    .await;

    let created = row(other.as_mut(), &format!("show create table {CHILD}")).await;
    let created = &created[1];
    for part in [
        "PRIMARY KEY (`id`)",
        "UNIQUE KEY",
        "FOREIGN KEY (`parent_id`)",
        "df_draft_child_label_idx",
        "CHECK",
        "DEFAULT 'none' COMMENT 'shown to people'",
        "COMMENT='it''s a child'",
    ] {
        assert!(created.contains(part), "{part}: {created}");
    }
    drop_both(other.as_mut(), "").await;
}

#[tokio::test]
async fn mysql_takes_a_draft() {
    mysql_creates_a_draft(Engine::MySql).await;
}

#[tokio::test]
async fn mariadb_takes_a_draft() {
    mysql_creates_a_draft(Engine::MariaDb).await;
}

#[tokio::test]
async fn sql_server_creates_a_draft() {
    let Some((config, password)) = mssql::test_server() else {
        return;
    };
    let _turn = mssql::catalog_turn().await;
    let connect = || async {
        let session = df_driver_mssql::connect(&config, Some(&password)).await;
        Box::new(session.expect("connects"))
    };
    let mut other = connect().await;
    prepare(other.as_mut(), "dbo.").await;

    create(&draft("dbo", "nvarchar(20)"), &config, connect().await).await;

    let found = row(
        other.as_mut(),
        "select (select cast(value as nvarchar(100)) from sys.extended_properties \
           where major_id = object_id('dbo.df_draft_child') and minor_id = 0), \
         (select cast(value as nvarchar(100)) from sys.extended_properties \
           where major_id = object_id('dbo.df_draft_child') and minor_id = 3), \
         (select count(*) from sys.indexes where name = 'df_draft_child_label_idx')",
    )
    .await;
    assert_eq!(found, ["it's a child", "shown to people", "1"]);

    // Read back, the table's draft has the comments and nothing to change.
    let definition = other.table_definition("dbo", CHILD).await.expect("reads");
    let definition = definition.expect("the table exists");
    let read = TableDraft::of_table(config.engine, "dbo", CHILD, definition).expect("reads");
    assert_eq!(read.comment, "it's a child");
    let comments: Vec<_> = read.columns.iter().map(|c| c.comment.as_str()).collect();
    assert_eq!(comments, ["", "", "shown to people"]);
    assert_eq!(read.changes(config.engine), []);
    drop_both(other.as_mut(), "dbo.").await;
}

#[tokio::test]
async fn sqlite_creates_a_draft() {
    let config = sqlite_config("draft");
    let mut other = sqlite(&config).await;
    prepare(other.as_mut(), "").await;

    create(&draft("main", "text"), &config, sqlite(&config).await).await;

    let found = row(
        other.as_mut(),
        "select (select count(*) from pragma_foreign_key_list('df_draft_child')), \
         (select count(*) from pragma_index_list('df_draft_child')), \
         (select dflt_value from pragma_table_info('df_draft_child') where name = 'label')",
    )
    .await;
    // The indexes of both keys, `int` not being the row id, and the designed one.
    assert_eq!(found, ["1", "3", "'none'"]);
}
