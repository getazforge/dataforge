//! Catalog queries. Listing a schema reads names only (`pg_class`, `pg_proc`); columns,
//! keys and indexes load when a table is described.

use std::collections::BTreeMap;

use df_driver_api::{
    ColumnInfo, DriverError, ErrorKind, ForeignKey, IndexDefinition, IndexInfo, KeyInfo,
    SchemaObjects, TableDetails, TableEntry, ViewDefinition,
};
use tokio_postgres::Row;
use tokio_postgres::types::ToSql;

use crate::{PgSession, error};

/// `pg_toast` and the per-session `pg_temp_*` schemas start with `pg_` as well.
const LIST_SCHEMAS: &str = "\
select n.nspname
from pg_catalog.pg_namespace n
where n.nspname !~ '^pg_' and n.nspname <> 'information_schema'
order by n.nspname";

const LIST_RELATIONS: &str = "\
select c.relname, c.relkind::text, coalesce(parent.relname, '')
from pg_catalog.pg_class c
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
left join pg_catalog.pg_inherits i on c.relispartition and i.inhrelid = c.oid
left join pg_catalog.pg_class parent on parent.oid = i.inhparent
where n.nspname = $1 and c.relkind in ('r', 'p', 'v', 'm', 'f')
order by c.relname";

const LIST_ROUTINES: &str = "\
select p.proname
from pg_catalog.pg_proc p
join pg_catalog.pg_namespace n on n.oid = p.pronamespace
where n.nspname = $1 and p.prokind in ('f', 'p')
order by p.proname";

/// Resolves the table once; every detail query starts from it.
const TABLE_OID: &str = "\
with t as (
  select c.oid from pg_catalog.pg_class c
  join pg_catalog.pg_namespace n on n.oid = c.relnamespace
  where n.nspname = $1 and c.relname = $2
)";

/// `ctid` names one row only in a plain table: a partitioned table repeats it across
/// partitions, and a view has none.
const IS_PLAIN_TABLE: &str = "\
select c.relkind = 'r'
from t join pg_catalog.pg_class c on c.oid = t.oid";

const COLUMNS: &str = "\
select a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod), not a.attnotnull,
  array(select e.enumlabel from pg_catalog.pg_enum e
        where e.enumtypid = a.atttypid order by e.enumsortorder)::text[]
from t join pg_catalog.pg_attribute a on a.attrelid = t.oid
where a.attnum > 0 and not a.attisdropped
order by a.attnum";

/// Key columns in key order; used by keys and foreign keys alike.
const CONSTRAINTS: &str = "\
select con.conname, con.contype::text,
  array(select a.attname from unnest(con.conkey) with ordinality k(num, ord)
        join pg_catalog.pg_attribute a on a.attrelid = con.conrelid and a.attnum = k.num
        order by k.ord)::text[],
  coalesce(rn.nspname, ''), coalesce(rc.relname, ''),
  array(select a.attname from unnest(con.confkey) with ordinality k(num, ord)
        join pg_catalog.pg_attribute a on a.attrelid = con.confrelid and a.attnum = k.num
        order by k.ord)::text[]
from t join pg_catalog.pg_constraint con on con.conrelid = t.oid
left join pg_catalog.pg_class rc on rc.oid = con.confrelid
left join pg_catalog.pg_namespace rn on rn.oid = rc.relnamespace
where con.contype in ('p', 'u', 'f')
order by con.conname";

const INDEXES: &str = "\
select ic.relname, ix.indisunique
from t join pg_catalog.pg_index ix on ix.indrelid = t.oid
join pg_catalog.pg_class ic on ic.oid = ix.indexrelid
order by ic.relname";

/// `pg_get_indexdef` renders columns, expressions, operator classes and predicates.
/// Everything up to the access method is cut off by rebuilding that prefix the way the
/// server writes it; a partitioned index says `ON ONLY`.
const INDEX_DEFINITION: &str = "\
select c.relname, t.relname, ix.indisunique, am.amname,
  substr(pg_catalog.pg_get_indexdef(c.oid), 1 + length(pg_catalog.format(
    'CREATE %sINDEX %I ON %s%I.%I USING %I ',
    case when ix.indisunique then 'UNIQUE ' else '' end, c.relname,
    case when c.relkind = 'I' then 'ONLY ' else '' end, n.nspname, t.relname, am.amname))),
  pg_catalog.obj_description(c.oid, 'pg_class'), ts.spcname::text,
  ix.indisclustered, ix.indisreplident
from pg_catalog.pg_index ix
join pg_catalog.pg_class c on c.oid = ix.indexrelid
join pg_catalog.pg_class t on t.oid = ix.indrelid
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
join pg_catalog.pg_am am on am.oid = c.relam
left join pg_catalog.pg_tablespace ts on ts.oid = c.reltablespace
where n.nspname = $1 and c.relname = $2";

const VIEW_DEFINITION: &str = "\
select pg_catalog.pg_get_viewdef(c.oid, true), pg_catalog.obj_description(c.oid, 'pg_class'),
  coalesce(c.reloptions, '{}')
from pg_catalog.pg_class c
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
where n.nspname = $1 and c.relname = $2 and c.relkind = 'v'";

const ROUTINE_SOURCE: &str = "\
select pg_catalog.pg_get_functiondef($1::text::pg_catalog.regprocedure)";

pub(crate) async fn list_schemas(session: &mut PgSession) -> Result<Vec<String>, DriverError> {
    query(session, LIST_SCHEMAS, &[])
        .await?
        .iter()
        .map(|row| get(row, 0))
        .collect()
}

pub(crate) async fn list_schema(
    session: &mut PgSession,
    schema: &str,
) -> Result<SchemaObjects, DriverError> {
    let mut objects = SchemaObjects::default();
    // Keyed by name: a partition may arrive before its parent, and `name` sorts the
    // same way here as in `pg_class` (C collation), so the order is kept.
    let mut tables: BTreeMap<String, TableEntry> = BTreeMap::new();
    for row in query(session, LIST_RELATIONS, &[&schema]).await? {
        let (name, kind, parent): (String, String, String) =
            (get(&row, 0)?, get(&row, 1)?, get(&row, 2)?);
        match kind.as_str() {
            "v" => objects.views.push(name),
            "m" => objects.materialized_views.push(name),
            _ if !parent.is_empty() => {
                let entry = table_entry(&mut tables, parent);
                entry.partitioned = true;
                entry.partitions.push(name);
            }
            _ => table_entry(&mut tables, name).partitioned |= kind == "p",
        }
    }
    objects.tables = tables.into_values().collect();
    for row in query(session, LIST_ROUTINES, &[&schema]).await? {
        objects.routines.push(get(&row, 0)?);
    }
    Ok(objects)
}

fn table_entry(tables: &mut BTreeMap<String, TableEntry>, name: String) -> &mut TableEntry {
    tables.entry(name.clone()).or_insert_with(|| TableEntry {
        name,
        ..TableEntry::default()
    })
}

pub(crate) async fn describe_table(
    session: &mut PgSession,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DriverError> {
    let params: [&(dyn ToSql + Sync); 2] = [&schema, &table];
    let mut details = TableDetails::default();
    for row in query(session, &format!("{TABLE_OID}\n{COLUMNS}"), &params).await? {
        details.columns.push(ColumnInfo {
            name: get(&row, 0)?,
            type_name: get(&row, 1)?,
            nullable: get(&row, 2)?,
            enum_labels: get(&row, 3)?,
        });
    }
    for row in query(session, &format!("{TABLE_OID}\n{IS_PLAIN_TABLE}"), &params).await? {
        if get::<bool>(&row, 0)? {
            details.row_locator = Some("ctid".to_owned());
        }
    }
    for row in query(session, &format!("{TABLE_OID}\n{CONSTRAINTS}"), &params).await? {
        add_constraint(&mut details, &row)?;
    }
    for row in query(session, &format!("{TABLE_OID}\n{INDEXES}"), &params).await? {
        details.indexes.push(IndexInfo {
            name: get(&row, 0)?,
            unique: get(&row, 1)?,
        });
    }
    Ok(details)
}

pub(crate) async fn describe_index(
    session: &mut PgSession,
    schema: &str,
    index: &str,
) -> Result<Option<IndexDefinition>, DriverError> {
    let rows = query(session, INDEX_DEFINITION, &[&schema, &index]).await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    Ok(Some(IndexDefinition {
        schema: schema.to_owned(),
        name: get(row, 0)?,
        table: get(row, 1)?,
        unique: get(row, 2)?,
        method: get(row, 3)?,
        elements: get(row, 4)?,
        comment: get(row, 5)?,
        tablespace: get(row, 6)?,
        clustered: get(row, 7)?,
        replica_identity: get(row, 8)?,
    }))
}

pub(crate) async fn describe_view(
    session: &mut PgSession,
    schema: &str,
    view: &str,
) -> Result<Option<ViewDefinition>, DriverError> {
    let rows = query(session, VIEW_DEFINITION, &[&schema, &view]).await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    Ok(Some(ViewDefinition {
        schema: schema.to_owned(),
        name: view.to_owned(),
        source: get(row, 0)?,
        comment: get(row, 1)?,
        options: get(row, 2)?,
    }))
}

pub(crate) async fn routine_source(
    session: &mut PgSession,
    signature: &str,
) -> Result<String, DriverError> {
    let rows = query(session, ROUTINE_SOURCE, &[&signature]).await?;
    // A select without `from` returns one row, or the server raised an error.
    let row = rows.first().ok_or_else(|| {
        DriverError::new(ErrorKind::Server, format!("no source for `{signature}`"))
    })?;
    get(row, 0)
}

fn add_constraint(details: &mut TableDetails, row: &Row) -> Result<(), DriverError> {
    let (name, kind, columns): (String, String, Vec<String>) =
        (get(row, 0)?, get(row, 1)?, get(row, 2)?);
    if kind == "f" {
        details.foreign_keys.push(ForeignKey {
            name,
            columns,
            referenced_schema: get(row, 3)?,
            referenced_table: get(row, 4)?,
            referenced_columns: get(row, 5)?,
        });
    } else {
        details.keys.push(KeyInfo {
            name,
            columns,
            primary: kind == "p",
        });
    }
    Ok(())
}

async fn query(
    session: &mut PgSession,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> Result<Vec<Row>, DriverError> {
    session.record(sql);
    session
        .client
        .query(sql, params)
        .await
        .map_err(error::from_pg)
}

fn get<'a, T: tokio_postgres::types::FromSql<'a>>(
    row: &'a Row,
    index: usize,
) -> Result<T, DriverError> {
    row.try_get(index).map_err(error::from_pg)
}
