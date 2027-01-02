//! The keys and the foreign keys of a table, and the foreign keys that point to it.

use df_driver_api::{DriverError, ForeignKey, KeyInfo, ReferencingKey, TableDetails};
use tokio_postgres::Row;
use tokio_postgres::types::ToSql;

use super::{TABLE_OIDS, get, query};
use crate::PgSession;

/// Key columns in key order; used by keys and foreign keys alike. A `where` follows.
const CONSTRAINTS: &str = "\
select con.conname, con.contype::text,
  array(select a.attname from unnest(con.conkey) with ordinality k(num, ord)
        join pg_catalog.pg_attribute a on a.attrelid = con.conrelid and a.attnum = k.num
        order by k.ord)::text[],
  coalesce(rn.nspname, ''), coalesce(rc.relname, ''),
  array(select a.attname from unnest(con.confkey) with ordinality k(num, ord)
        join pg_catalog.pg_attribute a on a.attrelid = con.confrelid and a.attnum = k.num
        order by k.ord)::text[],
  n.nspname, c.relname
from t cross join pg_catalog.pg_constraint con
join pg_catalog.pg_class c on c.oid = con.conrelid
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
left join pg_catalog.pg_class rc on rc.oid = con.confrelid
left join pg_catalog.pg_namespace rn on rn.oid = rc.relnamespace";

const OF_THE_TABLE: &str = "\
where con.conrelid = t.oid and con.contype in ('p', 'u', 'f')
order by con.conname";

/// The key of a partitioned table is repeated in each partition, on either side: only the
/// one the others come from is kept.
const TO_THE_TABLE: &str = "\
where con.confrelid = t.oid and con.contype = 'f' and not exists (
  select from pg_catalog.pg_constraint p
  where p.oid = con.conparentid and p.confrelid = con.confrelid)
order by n.nspname, c.relname, con.conname";

/// Adds the keys and the foreign keys of the table.
pub(super) async fn describe(
    session: &mut PgSession,
    params: &[&(dyn ToSql + Sync)],
    details: &mut TableDetails,
) -> Result<(), DriverError> {
    let sql = format!("{TABLE_OIDS}\n{CONSTRAINTS}\n{OF_THE_TABLE}");
    let rows = query(session, &sql, params).await?;
    rows.iter().try_for_each(|row| add(details, row))
}

pub(crate) async fn referencing_keys(
    session: &mut PgSession,
    schema: &str,
    table: &str,
) -> Result<Vec<ReferencingKey>, DriverError> {
    let sql = format!("{TABLE_OIDS}\n{CONSTRAINTS}\n{TO_THE_TABLE}");
    let rows = query(session, &sql, &[&schema, &[table].as_slice()]).await?;
    rows.iter()
        .map(|row| {
            Ok(ReferencingKey {
                schema: get(row, 6)?,
                table: get(row, 7)?,
                key: foreign_key(row)?,
            })
        })
        .collect()
}

fn add(details: &mut TableDetails, row: &Row) -> Result<(), DriverError> {
    let kind: &str = get(row, 1)?;
    if kind == "f" {
        details.foreign_keys.push(foreign_key(row)?);
    } else {
        details.keys.push(KeyInfo {
            name: get(row, 0)?,
            columns: get(row, 2)?,
            primary: kind == "p",
        });
    }
    Ok(())
}

/// A row of [`CONSTRAINTS`] that is a foreign key.
fn foreign_key(row: &Row) -> Result<ForeignKey, DriverError> {
    Ok(ForeignKey {
        name: get(row, 0)?,
        columns: get(row, 2)?,
        referenced_schema: get(row, 3)?,
        referenced_table: get(row, 4)?,
        referenced_columns: get(row, 5)?,
    })
}
