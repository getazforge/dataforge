//! A table and a query tab of one test, for the transaction tests.

use df_core::{QueryTab, TxMode};
use df_driver_mssql::MssqlSession;

use crate::support::{DropOnExit, rows, run, session, test_server};

/// Creates `dbo.{name}` of this process and returns it with a second session.
pub async fn table(id: &str) -> Option<(String, DropOnExit, MssqlSession)> {
    let mut other = session().await?;
    let name = format!("df_tx_{}_{id}", std::process::id());
    let cleanup = DropOnExit::new([format!("table dbo.{name}")]);
    let definition = "(id int primary key, qty int)";
    run(&mut other, &format!("create table dbo.{name} {definition}")).await;
    Some((name, cleanup, other))
}

pub async fn tab(mode: TxMode) -> QueryTab {
    let (config, _) = test_server().unwrap();
    let session = Box::new(session().await.unwrap());
    QueryTab::new(session, &config, mode)
}

/// `id:qty` of every row, as another session sees them.
pub async fn stored(session: &mut MssqlSession, table: &str) -> Vec<String> {
    let sql = format!("select concat(id, ':', qty) from dbo.{table} order by id");
    let set = rows(session, &sql).await;
    set.rows
        .into_iter()
        .filter_map(|mut r| r.remove(0))
        .collect()
}
