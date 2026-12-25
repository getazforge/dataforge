//! Modify table on SQL Server, for columns that carry a default constraint. They run when
//! `DF_TEST_MSSQL_PORT` is set, with the variables of the driver's tests. The catalog
//! states expected are what `sqlcmd` shows. Each test works in its own table.

// Helpers outside `#[test]` functions panic on purpose: a broken setup should stop the test.
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "../../../drivers/df-driver-mssql/tests/support/mod.rs"]
mod support;

use df_core::{ConfirmAnswer, QueryTab, ScriptConfirmation, TableChange, TxMode};
use df_driver_api::Engine;
use df_driver_mssql::MssqlSession;
use support::{DropOnExit, rows, run, session, test_server};
use tokio::sync::{Mutex, MutexGuard};

/// One test at a time: creating, altering and dropping tables locks catalog rows, which
/// the constraint lookup of another test reads, and SQL Server ends one of the two as a
/// deadlock victim.
static CATALOG: Mutex<()> = Mutex::const_new(());

/// A tab, a second session and `dbo.{name}` of this process, with the columns of
/// `definition`.
struct Table {
    name: String,
    other: MssqlSession,
    tab: QueryTab,
    _cleanup: DropOnExit,
    /// Last, so that it is released after the table is dropped.
    _turn: MutexGuard<'static, ()>,
}

impl Table {
    async fn create(id: &str, definition: &str) -> Option<Self> {
        let turn = CATALOG.lock().await;
        let mut other = session().await?;
        let name = format!("df_schema_{}_{id}", std::process::id());
        let cleanup = DropOnExit::new([format!("table dbo.{name}")]);
        run(&mut other, &format!("create table dbo.{name} {definition}")).await;
        let (config, _) = test_server()?;
        let tab = QueryTab::new(Box::new(session().await?), &config, TxMode::Auto);
        Some(Self {
            name,
            other,
            tab,
            _cleanup: cleanup,
            _turn: turn,
        })
    }

    /// Runs what Modify table would: `Err` holds the server's message.
    async fn modify(&mut self, changes: &[TableChange]) -> Result<(), String> {
        let confirmation = ScriptConfirmation::modify_table_on(
            Engine::SqlServer,
            &mut self.other,
            "dbo",
            &self.name,
            changes,
        )
        .await
        .expect("writes the script");
        let run = confirmation
            .answer(ConfirmAnswer::Run, &mut self.tab)
            .await
            .expect("runs");
        for result in run.statements {
            result.outcome.map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// `column type(bytes)|constraint|definition` of every column, the last two empty
    /// where it has no default.
    async fn columns(&mut self) -> Vec<String> {
        let sql = format!(
            "select concat(c.name, ' ', type_name(c.user_type_id), '(', c.max_length, ')|', \
               d.name, '|', d.definition) \
             from sys.columns c \
             left join sys.default_constraints d on d.object_id = c.default_object_id \
             where c.object_id = object_id(N'dbo.{}') order by c.column_id",
            self.name
        );
        first_column(&mut self.other, &sql).await
    }

    /// The name of the default constraint on `column`.
    async fn constraint(&mut self, column: &str) -> String {
        let sql = format!(
            "select name from sys.default_constraints \
             where parent_object_id = object_id(N'dbo.{}') \
             and col_name(parent_object_id, parent_column_id) = N'{column}'",
            self.name
        );
        first_column(&mut self.other, &sql).await.remove(0)
    }

    /// Adds a row of defaults and returns `column` of every row.
    async fn insert_defaults(&mut self, column: &str) -> Vec<String> {
        let table = format!("dbo.{}", self.name);
        run(
            &mut self.other,
            &format!("insert into {table} default values"),
        )
        .await;
        first_column(&mut self.other, &format!("select {column} from {table}")).await
    }
}

async fn first_column(session: &mut MssqlSession, sql: &str) -> Vec<String> {
    let set = rows(session, sql).await;
    set.rows
        .into_iter()
        .filter_map(|mut row| row.remove(0))
        .collect()
}

fn drop_column(name: &str) -> TableChange {
    TableChange::DropColumn {
        name: name.to_owned(),
    }
}

fn retype(name: &str, data_type: &str) -> TableChange {
    TableChange::RetypeColumn {
        name: name.to_owned(),
        data_type: data_type.to_owned(),
    }
}

#[tokio::test]
async fn drops_columns_whatever_their_default_is_called() {
    // The second column has a closing bracket and a quote in its name.
    let definition = "(id int, [a]]b'c] int default 7, named int \
         constraint [df_schema ]]'] default 1, plain int)";
    let Some(mut table) = Table::create("drop", definition).await else {
        return;
    };
    assert!(table.constraint("a]b''c").await.starts_with("DF__"));

    let changes = [
        drop_column("a]b'c"),
        drop_column("named"),
        drop_column("plain"),
    ];
    table.modify(&changes).await.expect("drops all three");

    assert_eq!(table.columns().await, ["id int(4)||"]);
}

#[tokio::test]
async fn a_retype_keeps_the_default_and_its_name() {
    let definition = "(n int not null default 7, m int constraint [df m]]'] default 8, \
         s varchar(10) default 'it''s')";
    let Some(mut table) = Table::create("retype", definition).await else {
        return;
    };
    let system = table.constraint("n").await;
    let text = table.constraint("s").await;
    assert!(system.starts_with("DF__"));

    let changes = [
        retype("n", "bigint"),
        TableChange::RenameColumn {
            name: "m".to_owned(),
            new_name: "renamed".to_owned(),
        },
        retype("renamed", "bigint"),
        retype("s", "nvarchar(20)"),
    ];
    table.modify(&changes).await.expect("retypes");

    assert_eq!(
        table.columns().await,
        [
            format!("n bigint(8)|{system}|((7))"),
            "renamed bigint(8)|df m]'|((8))".to_owned(),
            format!("s nvarchar(40)|{text}|('it''s')"),
        ]
    );
    assert_eq!(table.insert_defaults("n + renamed").await, ["15"]);
}

#[tokio::test]
async fn a_default_that_cannot_convert_leaves_the_table_as_it_was() {
    let definition = "(v varchar(40) constraint df_schema_v default newid(), other int)";
    let Some(mut table) = Table::create("convert", definition).await else {
        return;
    };
    let before = table.columns().await;

    // The empty column converts to int; the default, a uniqueidentifier, does not.
    let changes = [drop_column("other"), retype("v", "int")];
    let refused = table.modify(&changes).await.expect_err("refused");

    assert!(refused.contains("Operand type clash"), "{refused}");
    assert_eq!(table.columns().await, before);
}

#[tokio::test]
async fn a_change_the_server_refuses_leaves_the_default_on() {
    let definition = "(k int constraint df_schema_k default 1, s varchar(9) default 'x')";
    let Some(mut table) = Table::create("refused", definition).await else {
        return;
    };
    let index = format!("create index ix_k on dbo.{}(k)", table.name);
    run(&mut table.other, &index).await;
    run(
        &mut table.other,
        &format!("insert into dbo.{} values (1, 'x')", table.name),
    )
    .await;
    let before = table.columns().await;

    // The index holds `k`, and `'x'` is no number.
    let changes = [
        (drop_column("k"), "ix_k"),
        (retype("k", "bigint"), "ix_k"),
        (retype("s", "int"), "Conversion failed"),
    ];
    for (change, reason) in changes {
        let refused = table.modify(std::slice::from_ref(&change)).await;
        let message = refused.expect_err("refused");
        assert!(message.contains(reason), "{change}: {message}");
        assert_eq!(table.columns().await, before, "{change}");
    }
}

#[tokio::test]
async fn a_default_keeps_a_backslash_before_a_line_break() {
    // The server stores a default's literal as the value it read, and reads that text as
    // T-SQL again for a new row, so only `kept`, written twice over, gives rows the pair.
    let definition = "(lf varchar(20) constraint df_schema_lf default 'a\\\\\n\nb''c', \
         crlf varchar(20) constraint df_schema_crlf default 'a\\\\\r\n\r\nb', \
         kept varchar(20) constraint df_schema_kept default 'a\\\\\\\n\n\nb', \
         [x\\\ny] int constraint df_schema_xy default 1, other int)";
    let Some(mut table) = Table::create("breaks", definition).await else {
        return;
    };
    let defaulted = |type_and_bytes: &str| {
        [
            format!("lf {type_and_bytes}|df_schema_lf|('a\\\nb''c')"),
            format!("crlf {type_and_bytes}|df_schema_crlf|('a\\\r\nb')"),
            format!("kept {type_and_bytes}|df_schema_kept|('a\\\\\n\nb')"),
        ]
    };
    assert_eq!(table.columns().await[..3], defaulted("varchar(20)"));

    let changes = ["lf", "crlf", "kept"].map(|name| retype(name, "nvarchar(30)"));
    table.modify(&changes).await.expect("retypes");
    assert_eq!(table.columns().await[..3], defaulted("nvarchar(60)"));

    let changes = [drop_column("x\\\ny"), drop_column("other")];
    table.modify(&changes).await.expect("drops both");
    assert_eq!(table.columns().await, defaulted("nvarchar(60)"));
    assert_eq!(table.insert_defaults("kept").await, ["a\\\nb"]);
}

#[tokio::test]
async fn renames_to_and_from_names_with_a_backslash_before_a_line_break() {
    let definition = "([a\\\n'b] int constraint df_schema_rename default 7, [c\\\r\nd] int)";
    let Some(mut table) = Table::create("rename", definition).await else {
        return;
    };
    let rename = |name: &str, new_name: &str| TableChange::RenameColumn {
        name: name.to_owned(),
        new_name: new_name.to_owned(),
    };

    let changes = [
        rename("a\\\n'b", "e\\\r\n'f"),
        rename("c\\\r\nd", "g\\\nh"),
        retype("e\\\r\n'f", "bigint"),
    ];
    table.modify(&changes).await.expect("renames and retypes");
    assert_eq!(
        table.columns().await,
        [
            "e\\\r\n'f bigint(8)|df_schema_rename|((7))",
            "g\\\nh int(4)||",
        ]
    );

    let changes = [drop_column("e\\\r\n'f")];
    table.modify(&changes).await.expect("drops");
    assert_eq!(table.columns().await, ["g\\\nh int(4)||"]);
}
