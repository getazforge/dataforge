//! Fixtures the seeds do not provide (D-04). Each is created by the harness and
//! dropped when the measurement is done.

use anyhow::Result;

use super::Native;

/// Schema holding `TEN_K_TABLES` empty tables, for the EXP-001 expansion limit.
pub const TEN_K_SCHEMA: &str = "cf_10k";
const TEN_K_TABLES: u32 = 10_000;

/// Tables per transaction: one transaction creating or dropping all of them would run
/// out of lock slots (`max_locks_per_transaction`).
const BATCH: u32 = 500;

pub async fn create_ten_k_schema(native: &Native) -> Result<()> {
    drop_ten_k_schema(native).await?;
    native
        .batch(&format!("create schema {TEN_K_SCHEMA}"))
        .await?;
    for_each_table(
        native,
        &format!("create table {TEN_K_SCHEMA}.t%s (id int primary key)"),
    )
    .await?;
    // Creating 10 000 tables at once leaves the catalog statistics stale, which a real
    // database's autovacuum would already have fixed.
    native
        .batch("analyze pg_catalog.pg_class, pg_catalog.pg_namespace, pg_catalog.pg_inherits")
        .await
}

pub async fn drop_ten_k_schema(native: &Native) -> Result<()> {
    let exists = native
        .rows(&format!(
            "select 1 from pg_namespace where nspname = '{TEN_K_SCHEMA}'"
        ))
        .await?;
    if exists.is_empty() {
        return Ok(());
    }
    for_each_table(native, &format!("drop table if exists {TEN_K_SCHEMA}.t%s")).await?;
    native
        .batch(&format!("drop schema {TEN_K_SCHEMA} cascade"))
        .await
}

/// Runs `statement` once per table number, `%s` standing for the number.
async fn for_each_table(native: &Native, statement: &str) -> Result<()> {
    for start in (1..=TEN_K_TABLES).step_by(BATCH as usize) {
        let end = start + BATCH - 1;
        native
            .batch(&format!("do $$ begin for i in {start}..{end} loop execute format('{statement}', i); end loop; end $$"))
            .await?;
    }
    Ok(())
}
