//! Catalog queries. Listing a schema reads names only (`pg_class`, `pg_proc`); columns,
//! keys and indexes load when a table is described.

use std::collections::BTreeMap;

use df_driver_api::{
    ColumnInfo, DriverError, ErrorKind, ForeignKey, IndexDefinition, IndexInfo, KeyInfo,
    RoutineEntry, RoutineKind, SchemaObjects, TableDetails, TableEntry, ViewDefinition,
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

/// The system schemas worth browsing: not `pg_toast` or `pg_temp_*`.
const LIST_SYSTEM_SCHEMAS: &str = "\
select n.nspname
from pg_catalog.pg_namespace n
where n.nspname in ('pg_catalog', 'information_schema')
order by n.nspname";

/// Each relation with the table it is listed under, empty for a top-level one. A
/// partition goes under its parent only within one schema, so a tree starts again at
/// every partition whose parent is elsewhere.
const LIST_RELATIONS: &str = "\
with recursive tree as (
  select c.oid, c.relname, c.relkind, c.relnamespace, null::name as top
  from pg_catalog.pg_class c
  join pg_catalog.pg_namespace n on n.oid = c.relnamespace
  where n.nspname = $1 and c.relkind in ('r', 'p', 'v', 'm', 'f') and not exists (
    select from pg_catalog.pg_inherits i
    join pg_catalog.pg_class p on p.oid = i.inhparent
    where c.relispartition and i.inhrelid = c.oid and p.relnamespace = c.relnamespace)
  union all
  select c.oid, c.relname, c.relkind, c.relnamespace, coalesce(t.top, t.relname)
  from tree t
  join pg_catalog.pg_inherits i on i.inhparent = t.oid
  join pg_catalog.pg_class c
    on c.oid = i.inhrelid and c.relispartition and c.relnamespace = t.relnamespace
)
select relname, relkind::text, coalesce(top, '') from tree
order by relname";

const LIST_ROUTINES: &str = "\
select p.proname, p.prokind::text, pg_catalog.pg_get_function_identity_arguments(p.oid)
from pg_catalog.pg_proc p
join pg_catalog.pg_namespace n on n.oid = p.pronamespace
where n.nspname = $1 and p.prokind in ('f', 'p')
order by p.proname, 3";

/// Resolves the table once; every detail query starts from it.
pub(crate) const TABLE_OID: &str = "\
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
/// The second definition column rebuilds everything up to the access method the way the
/// server writes it (a partitioned index says `ON ONLY`), for `index_elements` to cut off.
const INDEX_DEFINITION: &str = "\
select c.relname, t.relname, ix.indisunique, am.amname,
  pg_catalog.pg_get_indexdef(c.oid),
  pg_catalog.format('CREATE %sINDEX %I ON %s%I.%I USING %I ',
    case when ix.indisunique then 'UNIQUE ' else '' end, c.relname,
    case when c.relkind = 'I' then 'ONLY ' else '' end, n.nspname, t.relname, am.amname),
  pg_catalog.obj_description(c.oid, 'pg_class'), ts.spcname::text,
  ix.indisclustered, ix.indisreplident
from pg_catalog.pg_index ix
join pg_catalog.pg_class c on c.oid = ix.indexrelid
join pg_catalog.pg_class t on t.oid = ix.indrelid
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
join pg_catalog.pg_am am on am.oid = c.relam
left join pg_catalog.pg_tablespace ts on ts.oid = c.reltablespace
where n.nspname = $1 and c.relname = $2";

/// What the view reads is what its `_RETURN` rule depends on; any other rule on a view
/// is about writing to it. The two arrays pair up by position.
const VIEW_DEFINITION: &str = "\
select pg_catalog.pg_get_viewdef(c.oid, true), pg_catalog.obj_description(c.oid, 'pg_class'),
  coalesce(c.reloptions, '{}'), c.relkind = 'm', reads.schemas, reads.names
from pg_catalog.pg_class c
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
cross join lateral (
  select coalesce(array_agg(rn.nspname::text order by rn.nspname, r.relname), '{}') as schemas,
    coalesce(array_agg(r.relname::text order by rn.nspname, r.relname), '{}') as names
  from pg_catalog.pg_class r
  join pg_catalog.pg_namespace rn on rn.oid = r.relnamespace
  where r.oid <> c.oid and r.relkind in ('r', 'p', 'v', 'm', 'f') and r.oid in (
    select d.refobjid
    from pg_catalog.pg_rewrite w
    join pg_catalog.pg_depend d
      on d.classid = 'pg_catalog.pg_rewrite'::regclass and d.objid = w.oid
    where w.ev_class = c.oid and w.rulename = '_RETURN'
      and d.refclassid = 'pg_catalog.pg_class'::regclass)
) reads
where n.nspname = $1 and c.relname = $2 and c.relkind in ('v', 'm')";

/// `regprocedure` reads types only, and the listing's identity arguments have names too.
const ROUTINE_SOURCE: &str = "\
select pg_catalog.pg_get_functiondef(coalesce(
    (select p.oid
     from pg_catalog.pg_proc p
     join pg_catalog.pg_namespace n on n.oid = p.pronamespace
     where pg_catalog.format('%I.%I(%s)', n.nspname, p.proname,
                             pg_catalog.pg_get_function_identity_arguments(p.oid)) = $1::text),
    $1::text::pg_catalog.regprocedure))";

pub(crate) async fn list_schemas(session: &mut PgSession) -> Result<Vec<String>, DriverError> {
    names(session, LIST_SCHEMAS).await
}

pub(crate) async fn list_system_schemas(
    session: &mut PgSession,
) -> Result<Vec<String>, DriverError> {
    names(session, LIST_SYSTEM_SCHEMAS).await
}

/// The first column of a query without parameters.
async fn names(session: &mut PgSession, sql: &str) -> Result<Vec<String>, DriverError> {
    query(session, sql, &[])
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
    // Keyed by name: a partition may arrive before its top table, and `name` sorts the
    // same way here as in `pg_class` (C collation), so the order is kept.
    let mut tables: BTreeMap<String, TableEntry> = BTreeMap::new();
    for row in query(session, LIST_RELATIONS, &[&schema]).await? {
        let (name, kind, top): (String, String, String) =
            (get(&row, 0)?, get(&row, 1)?, get(&row, 2)?);
        match kind.as_str() {
            "v" => objects.views.push(name),
            "m" => objects.materialized_views.push(name),
            _ if !top.is_empty() => {
                let entry = table_entry(&mut tables, top);
                entry.partitioned = true;
                entry.partitions.push(name);
            }
            _ => table_entry(&mut tables, name).partitioned |= kind == "p",
        }
    }
    objects.tables = tables.into_values().collect();
    for row in query(session, LIST_ROUTINES, &[&schema]).await? {
        objects.routines.push(routine(&row)?);
    }
    Ok(objects)
}

fn routine(row: &Row) -> Result<RoutineEntry, DriverError> {
    let kind = match get::<&str>(row, 1)? {
        "f" => RoutineKind::Function,
        "p" => RoutineKind::Procedure,
        other => {
            return Err(DriverError::new(
                ErrorKind::Server,
                format!("unknown routine kind `{other}`"),
            ));
        }
    };
    Ok(RoutineEntry {
        name: get(row, 0)?,
        kind,
        arguments: get(row, 2)?,
    })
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
    let (definition, prefix): (&str, &str) = (get(row, 4)?, get(row, 5)?);
    Ok(Some(IndexDefinition {
        schema: schema.to_owned(),
        name: get(row, 0)?,
        table: get(row, 1)?,
        unique: get(row, 2)?,
        method: get(row, 3)?,
        elements: index_elements(index, definition, prefix)?,
        comment: get(row, 6)?,
        tablespace: get(row, 7)?,
        clustered: get(row, 8)?,
        replica_identity: get(row, 9)?,
    }))
}

/// What follows `prefix` in an index definition: the column list and its clauses. A
/// definition written any other way is refused, since cutting it would garble them.
fn index_elements(index: &str, definition: &str, prefix: &str) -> Result<String, DriverError> {
    let elements = definition.strip_prefix(prefix).ok_or_else(|| {
        DriverError::new(
            ErrorKind::Server,
            format!(
                "cannot read index `{index}`: its definition `{definition}` \
                 does not start with `{prefix}`"
            ),
        )
    })?;
    Ok(elements.to_owned())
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
    let (schemas, names): (Vec<String>, Vec<String>) = (get(row, 4)?, get(row, 5)?);
    Ok(Some(ViewDefinition {
        schema: schema.to_owned(),
        name: view.to_owned(),
        source: get(row, 0)?,
        comment: get(row, 1)?,
        options: get(row, 2)?,
        materialized: get(row, 3)?,
        reads: schemas.into_iter().zip(names).collect(),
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

pub(crate) async fn query(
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

pub(crate) fn get<'a, T: tokio_postgres::types::FromSql<'a>>(
    row: &'a Row,
    index: usize,
) -> Result<T, DriverError> {
    row.try_get(index).map_err(error::from_pg)
}

#[cfg(test)]
mod tests {
    use super::index_elements;

    #[test]
    fn index_elements_are_what_follows_the_prefix() {
        for (definition, prefix, elements) in [
            (
                "CREATE INDEX i ON s.t USING btree (a DESC) WHERE (a > 0)",
                "CREATE INDEX i ON s.t USING btree ",
                "(a DESC) WHERE (a > 0)",
            ),
            (
                "CREATE UNIQUE INDEX i ON ONLY s.t USING btree (at)",
                "CREATE UNIQUE INDEX i ON ONLY s.t USING btree ",
                "(at)",
            ),
            (
                r#"CREATE INDEX "By ""A""" ON "My Schema"."Order" USING btree ("A b")"#,
                r#"CREATE INDEX "By ""A""" ON "My Schema"."Order" USING btree "#,
                r#"("A b")"#,
            ),
        ] {
            let read = index_elements("i", definition, prefix).map_err(|e| e.message);
            assert_eq!(read, Ok(elements.to_owned()), "{definition}");
        }
    }

    #[test]
    fn a_definition_with_another_prefix_is_refused() {
        for (definition, prefix) in [
            (
                "CREATE INDEX i ON ONLY s.t USING btree (a)",
                "CREATE INDEX i ON s.t USING btree ",
            ),
            (
                r#"CREATE INDEX "I" ON s.t USING btree (a)"#,
                "CREATE INDEX I ON s.t USING btree ",
            ),
            ("", "CREATE INDEX i ON s.t USING btree "),
        ] {
            let message = index_elements("By A", definition, prefix).map_err(|e| e.message);
            assert_eq!(
                message,
                Err(format!(
                    "cannot read index `By A`: its definition `{definition}` \
                     does not start with `{prefix}`"
                ))
            );
        }
    }
}
