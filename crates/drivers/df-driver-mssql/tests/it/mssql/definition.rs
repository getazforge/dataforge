//! `table_definition` against a real server; see `mssql.rs` for the variables. Each test
//! creates the tables it reads, named after its process, and drops them.

use crate::support::{DropOnExit, catalog_turn, run, session};
use df_driver_api::{ColumnDefault, ErrorKind, IdentityOptions, Session, TableDefinition};
use df_driver_mssql::MssqlSession;

fn name(suffix: &str) -> String {
    format!("df_def_{}_{suffix}", std::process::id())
}

async fn definition(session: &mut MssqlSession, table: &str) -> TableDefinition {
    session
        .table_definition("dbo", table)
        .await
        .expect("reads")
        .expect("the table exists")
}

#[tokio::test]
async fn reads_columns_keys_checks_and_indexes() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let (parent, child, alias) = (name("parent"), name("child"), name("code"));
    let _cleanup = DropOnExit::new([
        format!("table dbo.{child}"),
        format!("table dbo.{parent}"),
        format!("type dbo.{alias}"),
    ]);
    run(&mut s, &format!("create type dbo.{alias} from varchar(8)")).await;
    run(
        &mut s,
        &format!("create table dbo.{parent} (a int, b int, primary key (a, b))"),
    )
    .await;
    run(
        &mut s,
        &format!(
            "create table dbo.{child} (\
             id bigint identity(5, -2) not null constraint {child}_pk primary key nonclustered, \
             [a]]b] nvarchar(20) collate Latin1_General_BIN2 null, \
             note varchar(max) null, \
             price decimal(14,2) not null default 0, \
             at datetime2(3) null default sysutcdatetime(), \
             twice as (price * 2) persisted, \
             code dbo.{alias} null, \
             pa int null, pb int null, \
             constraint {child}_uq unique clustered (price desc, id), \
             constraint {child}_ck check (price >= 0), \
             constraint {child}_fk foreign key (pa, pb) references dbo.{parent} (a, b) \
               on delete set null)"
        ),
    )
    .await;
    run(
        &mut s,
        &format!(
            "create unique index {child}_ix on dbo.{child} (pa desc, pb) include (note, at) \
             where pa is not null"
        ),
    )
    .await;

    let found = definition(&mut s, &child).await;

    assert!(found.ordinary);
    assert_eq!(found.comment, None);
    let columns: Vec<_> = found
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.type_name.as_str(), c.not_null))
        .collect();
    let alias_type = format!("[dbo].[{alias}]");
    assert_eq!(
        columns,
        [
            ("id", "bigint", true),
            ("a]b", "nvarchar(20)", false),
            ("note", "varchar(max)", false),
            ("price", "decimal(14,2)", true),
            ("at", "datetime2(3)", false),
            ("twice", "decimal(16,2)", false),
            ("code", alias_type.as_str(), false),
            ("pa", "int", false),
            ("pb", "int", false),
        ]
    );
    let collations: Vec<_> = found
        .columns
        .iter()
        .filter_map(|c| Some((c.name.as_str(), c.collation.as_deref()?)))
        .collect();
    assert_eq!(collations, [("a]b", "Latin1_General_BIN2")]);
    assert_eq!(
        found.columns[0].default,
        ColumnDefault::Identity { always: false }
    );
    let numbers = IdentityOptions {
        start: 5,
        step: -2,
        bounds: None,
    };
    assert_eq!(found.columns[0].identity, Some(numbers));
    assert_eq!(found.columns[1].identity, None);
    assert_eq!(found.columns[1].default, ColumnDefault::None);
    let expression = |text: &str| ColumnDefault::Expression(text.to_owned());
    assert_eq!(found.columns[3].default, expression("((0))"));
    assert_eq!(found.columns[4].default, expression("(sysutcdatetime())"));
    assert_eq!(
        found.columns[5].default,
        ColumnDefault::Generated {
            expression: "([price]*(2))".to_owned(),
            stored: true,
        }
    );

    let constraints: Vec<_> = found
        .constraints
        .iter()
        .map(|c| (c.name.clone(), c.definition.clone()))
        .collect();
    assert_eq!(
        constraints,
        [
            (
                format!("{child}_pk"),
                "PRIMARY KEY NONCLUSTERED ([id])".to_owned()
            ),
            (
                format!("{child}_uq"),
                "UNIQUE CLUSTERED ([price] DESC, [id])".to_owned()
            ),
            (format!("{child}_ck"), "CHECK ([price]>=(0))".to_owned()),
            (
                format!("{child}_fk"),
                format!(
                    "FOREIGN KEY ([pa], [pb]) REFERENCES [dbo].[{parent}] ([a], [b]) \
                     ON DELETE SET NULL"
                )
            ),
        ]
    );
    assert_eq!(
        found.constraints[3].references,
        Some(("dbo".to_owned(), parent))
    );

    let [index] = found.indexes.as_slice() else {
        panic!("one index: {:?}", found.indexes);
    };
    assert_eq!(index.name, format!("{child}_ix"));
    assert!(index.unique);
    assert_eq!(index.method, "nonclustered");
    assert_eq!(
        index.elements,
        "([pa] DESC, [pb]) INCLUDE ([note], [at]) WHERE ([pa] IS NOT NULL)"
    );
}

#[tokio::test]
async fn reads_the_comments_of_a_table_and_its_columns() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    let table = name("comments");
    let _cleanup = DropOnExit::new([format!("table dbo.{table}")]);
    run(
        &mut s,
        &format!("create table dbo.{table} (said int, unsaid int, blank int)"),
    )
    .await;
    // `other` is a property that is no comment.
    for (property, value, column) in [
        ("MS_Description", "the user's things", None),
        ("MS_Description", "shown \u{2192} people", Some("said")),
        ("MS_Description", "", Some("blank")),
        ("other", "not shown", Some("unsaid")),
    ] {
        let level2 = column.map_or_else(String::new, |column| format!(", N'COLUMN', N'{column}'"));
        let value = value.replace('\'', "''");
        run(
            &mut s,
            &format!(
                "exec sys.sp_addextendedproperty N'{property}', N'{value}', \
                 N'SCHEMA', N'dbo', N'TABLE', N'{table}'{level2}"
            ),
        )
        .await;
    }

    let found = definition(&mut s, &table).await;

    assert_eq!(found.comment.as_deref(), Some("the user's things"));
    let comments: Vec<_> = found.columns.iter().map(|c| c.comment.as_deref()).collect();
    assert_eq!(comments, [Some("shown \u{2192} people"), None, None]);
}

#[tokio::test]
async fn a_missing_table_is_none_and_a_masked_column_is_not_left_out() {
    let Some(mut s) = session().await else { return };
    let _turn = catalog_turn().await;
    assert_eq!(
        s.table_definition("dbo", &name("absent")).await.unwrap(),
        None
    );
    let table = name("masked");
    let _cleanup = DropOnExit::new([format!("table dbo.{table}")]);
    run(
        &mut s,
        &format!(
            "create table dbo.{table} (m varchar(10) masked with (function = 'default()') null)"
        ),
    )
    .await;
    let error = s.table_definition("dbo", &table).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert_eq!(
        error.message,
        "column m is masked, which DataForge cannot keep yet"
    );
}
