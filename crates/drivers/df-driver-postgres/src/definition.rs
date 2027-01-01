//! Catalog queries for DDL generation. Text that is fragile to rebuild (expressions,
//! constraints, index definitions) is printed by the server.

use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, DriverError, IdentityOptions,
    PartitionOf, SequenceDefinition, TableDefinition, TypeAttribute, TypeDefinition, TypeKind,
};
use tokio_postgres::Row;
use tokio_postgres::types::ToSql;

use crate::PgSession;
use crate::catalog::{TABLE_OID, describe_index, get, query};

const TABLE: &str = "\
select c.relkind = 'r', pg_catalog.obj_description(c.oid, 'pg_class'),
  case when c.relkind = 'p' then pg_catalog.pg_get_partkeydef(c.oid) end,
  pn.nspname, p.relname, pg_catalog.pg_get_expr(c.relpartbound, c.oid)
from t join pg_catalog.pg_class c on c.oid = t.oid
left join pg_catalog.pg_inherits i on c.relispartition and i.inhrelid = c.oid
left join pg_catalog.pg_class p on p.oid = i.inhparent
left join pg_catalog.pg_namespace pn on pn.oid = p.relnamespace";

const PARTITIONS: &str = "\
select n.nspname, c.relname
from t join pg_catalog.pg_inherits i on i.inhparent = t.oid
join pg_catalog.pg_class c on c.oid = i.inhrelid and c.relispartition
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
order by c.relname, n.nspname";

/// Whether the column `a`, with the default `d`, is a serial one: an integer whose
/// default takes numbers from a sequence the column owns. Null or false when not.
/// A serial column is scripted as an identity one, which a partition cannot declare,
/// nor a partitioned table before PostgreSQL 17.
macro_rules! serial {
    () => {
        "not exists (select from pg_catalog.pg_class k
      where k.oid = a.attrelid and (k.relispartition
        or k.relkind = 'p' and pg_catalog.current_setting('server_version_num')::int < 170000))
    and a.atttypid in ('int2'::regtype, 'int4'::regtype, 'int8'::regtype)
    and pg_catalog.pg_get_expr(d.adbin, d.adrelid) like 'nextval(%'
    and exists (
      select from pg_catalog.pg_depend uses
      join pg_catalog.pg_depend owns on owns.classid = 'pg_class'::regclass
        and owns.objid = uses.refobjid and owns.deptype = 'a'
        and owns.refobjid = a.attrelid and owns.refobjsubid = a.attnum
      where uses.classid = 'pg_attrdef'::regclass and uses.objid = d.oid
        and uses.refclassid = 'pg_class'::regclass)"
    };
}

/// The value before the comment tells a serial column. A partition's columns are only
/// those it adds something to: what equals the parent's (`pa`, `pd`) is left out.
const COLUMNS: &str = concat!(
    "\
select a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod),
  case when a.attcollation <> ty.typcollation
    then pg_catalog.quote_ident(cn.nspname) || '.' || pg_catalog.quote_ident(co.collname) end,
  a.attnotnull and not coalesce(pa.attnotnull, false),
  case when c.relispartition then '' else a.attidentity::text end, a.attgenerated::text,
  own.expression,
  ",
    serial!(),
    ",
  pg_catalog.col_description(a.attrelid, a.attnum),
  numbers.seqstart, numbers.seqincrement, numbers.seqmin, numbers.seqmax
from t join pg_catalog.pg_class c on c.oid = t.oid
join pg_catalog.pg_attribute a on a.attrelid = t.oid
join pg_catalog.pg_type ty on ty.oid = a.atttypid
left join pg_catalog.pg_collation co on co.oid = a.attcollation
left join pg_catalog.pg_namespace cn on cn.oid = co.collnamespace
left join pg_catalog.pg_attrdef d on d.adrelid = a.attrelid and d.adnum = a.attnum
left join pg_catalog.pg_inherits i on c.relispartition and i.inhrelid = c.oid
left join pg_catalog.pg_attribute pa
  on pa.attrelid = i.inhparent and pa.attname = a.attname and not pa.attisdropped
left join pg_catalog.pg_attrdef pd on pd.adrelid = pa.attrelid and pd.adnum = pa.attnum
left join pg_catalog.pg_depend numbered on a.attidentity <> '' and numbered.deptype = 'i'
  and numbered.classid = 'pg_class'::regclass and numbered.refclassid = 'pg_class'::regclass
  and numbered.refobjid = a.attrelid and numbered.refobjsubid = a.attnum
left join pg_catalog.pg_sequence numbers on numbers.seqrelid = numbered.objid
cross join lateral (select nullif(pg_catalog.pg_get_expr(d.adbin, d.adrelid),
  pg_catalog.pg_get_expr(pd.adbin, pd.adrelid)) as expression) own
where a.attnum > 0 and not a.attisdropped
  and (not c.relispartition or a.attnotnull and not pa.attnotnull or own.expression is not null
    or pg_catalog.col_description(a.attrelid, a.attnum) is not null)
order by a.attnum"
);

/// A constraint with a parent is a copy the server made: a partition's of its parent's,
/// or a foreign key's for one partition of the table it points to.
const CONSTRAINTS: &str = "\
select con.conname, pg_catalog.pg_get_constraintdef(con.oid), rn.nspname, rc.relname
from t join pg_catalog.pg_class c on c.oid = t.oid
join pg_catalog.pg_constraint con on con.conrelid = t.oid
left join pg_catalog.pg_class rc on rc.oid = con.confrelid
left join pg_catalog.pg_namespace rn on rn.oid = rc.relnamespace
where con.contype in ('p', 'u', 'x', 'c', 'f') and con.conparentid = 0
  and (not c.relispartition or con.conislocal)
order by pg_catalog.strpos('puxcf', con.contype::text), con.conname";

/// Only the names: each index is then read by `describe_index`.
const INDEXES: &str = "\
select ic.relname
from t join pg_catalog.pg_index ix on ix.indrelid = t.oid
join pg_catalog.pg_class ic on ic.oid = ix.indexrelid
where ix.indisvalid and not exists (
  select from pg_catalog.pg_inherits h where h.inhrelid = ix.indexrelid)
  and not exists (
  select from pg_catalog.pg_constraint con
  where con.conrelid = t.oid and con.conindid = ix.indexrelid and con.contype in ('p', 'u', 'x'))
order by ic.relname";

/// Domains, enums and free-standing composite types (a table's row type is not one),
/// except those an extension brings. `parts` are the types each is built from, with
/// arrays counted as their element.
const TYPES: &str = "\
with types as (
  select t.oid, t.typname, t.typtype, t.typbasetype, t.typrelid, t.typtypmod,
    t.typcollation, t.typdefault, t.typnotnull, t.typnamespace
  from pg_catalog.pg_type t
  join pg_catalog.pg_namespace n on n.oid = t.typnamespace
  left join pg_catalog.pg_class c on c.oid = t.typrelid
  where n.nspname = $1 and (t.typtype in ('d', 'e') or c.relkind = 'c')
    and not exists (select from pg_catalog.pg_depend e
      where e.classid = 'pg_type'::regclass and e.objid = t.oid and e.deptype = 'e')
)
select t.typname, t.typtype::text,
  array(select distinct used.typname::text from (
      select t.typbasetype as oid where t.typtype = 'd'
      union all select a.atttypid from pg_catalog.pg_attribute a
        where a.attrelid = t.typrelid and a.attnum > 0 and not a.attisdropped) parts
    join pg_catalog.pg_type p on p.oid = parts.oid
    join pg_catalog.pg_type used
      on used.oid = case when p.typcategory = 'A' then p.typelem else p.oid end
    where used.typnamespace = t.typnamespace and used.oid <> t.oid)::text[],
  case when t.typtype = 'd' then pg_catalog.format_type(t.typbasetype, t.typtypmod) end,
  case when t.typtype = 'd' and t.typcollation <> base.typcollation
    then pg_catalog.quote_ident(cn.nspname) || '.' || pg_catalog.quote_ident(co.collname) end,
  t.typdefault, t.typnotnull,
  array(select e.enumlabel::text from pg_catalog.pg_enum e
    where e.enumtypid = t.oid order by e.enumsortorder)
from types t
left join pg_catalog.pg_type base on base.oid = t.typbasetype
left join pg_catalog.pg_collation co on co.oid = t.typcollation
left join pg_catalog.pg_namespace cn on cn.oid = co.collnamespace
order by t.typname";

const DOMAIN_CHECKS: &str = "\
select con.conname, pg_catalog.pg_get_constraintdef(con.oid)
from pg_catalog.pg_constraint con
join pg_catalog.pg_type t on t.oid = con.contypid
join pg_catalog.pg_namespace n on n.oid = t.typnamespace
where n.nspname = $1 and t.typname = $2 and con.contype = 'c'
order by con.conname";

const ATTRIBUTES: &str = "\
select a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod),
  case when a.attcollation <> ty.typcollation
    then pg_catalog.quote_ident(cn.nspname) || '.' || pg_catalog.quote_ident(co.collname) end
from pg_catalog.pg_type t
join pg_catalog.pg_namespace n on n.oid = t.typnamespace
join pg_catalog.pg_attribute a on a.attrelid = t.typrelid
join pg_catalog.pg_type ty on ty.oid = a.atttypid
left join pg_catalog.pg_collation co on co.oid = a.attcollation
left join pg_catalog.pg_namespace cn on cn.oid = co.collnamespace
where n.nspname = $1 and t.typname = $2 and a.attnum > 0 and not a.attisdropped
order by a.attnum";

/// Sequences, except those an extension brings and those a column's own definition
/// creates: an identity column's, and the one that makes a `not null` column serial
/// (see [`column`]). `d` is the column that owns the sequence, `a` and `def` describe it.
const SEQUENCES: &str = concat!(
    "\
select c.relname, pg_catalog.format_type(s.seqtypid, null), s.seqstart, s.seqincrement,
  s.seqmin, s.seqmax, s.seqcache, s.seqcycle,
  pg_catalog.obj_description(c.oid, 'pg_class'), t.relname, a.attname
from pg_catalog.pg_sequence s
join pg_catalog.pg_class c on c.oid = s.seqrelid
join pg_catalog.pg_namespace n on n.oid = c.relnamespace
left join pg_catalog.pg_depend own on own.classid = 'pg_class'::regclass and own.objid = c.oid
  and own.refclassid = 'pg_class'::regclass and own.refobjsubid > 0
  and own.deptype in ('a', 'i')
left join pg_catalog.pg_class t on t.oid = own.refobjid
left join pg_catalog.pg_attribute a on a.attrelid = own.refobjid and a.attnum = own.refobjsubid
left join pg_catalog.pg_attrdef d on d.adrelid = a.attrelid and d.adnum = a.attnum
where n.nspname = $1 and own.deptype is distinct from 'i'
  and not exists (select from pg_catalog.pg_depend e
    where e.classid = 'pg_class'::regclass and e.objid = c.oid and e.deptype = 'e')
  and coalesce(not (a.attnotnull and ",
    serial!(),
    "
    and exists (select from pg_catalog.pg_depend r
      where r.classid = 'pg_attrdef'::regclass and r.objid = d.oid
        and r.refclassid = 'pg_class'::regclass and r.refobjid = c.oid)), true)
order by c.relname"
);

pub(crate) async fn sequences(
    session: &mut PgSession,
    schema: &str,
) -> Result<Vec<SequenceDefinition>, DriverError> {
    query(session, SEQUENCES, &[&schema])
        .await?
        .iter()
        .map(|row| {
            let owner: (Option<String>, Option<String>) = (get(row, 9)?, get(row, 10)?);
            Ok(SequenceDefinition {
                schema: schema.to_owned(),
                name: get(row, 0)?,
                data_type: get(row, 1)?,
                start: get(row, 2)?,
                increment: get(row, 3)?,
                min_value: get(row, 4)?,
                max_value: get(row, 5)?,
                cache: get(row, 6)?,
                cycle: get(row, 7)?,
                comment: get(row, 8)?,
                owned_by: owner.0.zip(owner.1),
            })
        })
        .collect()
}

pub(crate) async fn table(
    session: &mut PgSession,
    schema: &str,
    table: &str,
) -> Result<Option<TableDefinition>, DriverError> {
    let params: [&(dyn ToSql + Sync); 2] = [&schema, &table];
    let Some(row) = of_table(session, TABLE, &params).await?.pop() else {
        return Ok(None);
    };
    let mut definition = TableDefinition {
        ordinary: get(&row, 0)?,
        comment: get(&row, 1)?,
        partition_key: get(&row, 2)?,
        partition_of: partition_of(&row)?,
        ..TableDefinition::default()
    };
    if definition.partition_key.is_some() {
        for row in of_table(session, PARTITIONS, &params).await? {
            definition.partitions.push((get(&row, 0)?, get(&row, 1)?));
        }
    }
    for row in of_table(session, COLUMNS, &params).await? {
        definition.columns.push(column(&row)?);
    }
    for row in of_table(session, CONSTRAINTS, &params).await? {
        let referenced: (Option<String>, Option<String>) = (get(&row, 2)?, get(&row, 3)?);
        definition.constraints.push(ConstraintDefinition {
            name: get(&row, 0)?,
            definition: get(&row, 1)?,
            references: referenced.0.zip(referenced.1),
        });
    }
    for row in of_table(session, INDEXES, &params).await? {
        let name: String = get(&row, 0)?;
        definition
            .indexes
            .extend(describe_index(session, schema, &name).await?);
    }
    Ok(Some(definition))
}

fn partition_of(row: &Row) -> Result<Option<PartitionOf>, DriverError> {
    let parent: (Option<String>, Option<String>) = (get(row, 3)?, get(row, 4)?);
    let bound: Option<String> = get(row, 5)?;
    Ok(parent
        .0
        .zip(parent.1)
        .zip(bound)
        .map(|((schema, table), bound)| PartitionOf {
            schema,
            table,
            bound,
        }))
}

async fn of_table(
    session: &mut PgSession,
    select: &str,
    params: &[&(dyn ToSql + Sync)],
) -> Result<Vec<Row>, DriverError> {
    query(session, &format!("{TABLE_OID}\n{select}"), params).await
}

fn column(row: &Row) -> Result<ColumnDefinition, DriverError> {
    let identity: String = get(row, 4)?;
    let generated: String = get(row, 5)?;
    let expression: Option<String> = get(row, 6)?;
    let serial: Option<bool> = get(row, 7)?;
    let not_null: bool = get(row, 3)?;
    let start: Option<i64> = get(row, 9)?;
    let options = match start {
        Some(start) if !identity.is_empty() => {
            let (step, minimum, maximum): (i64, i64, i64) =
                (get(row, 10)?, get(row, 11)?, get(row, 12)?);
            Some(IdentityOptions {
                start: start.into(),
                step: step.into(),
                bounds: Some((minimum.into(), maximum.into())),
            })
        }
        _ => None,
    };
    let default = match expression {
        _ if !identity.is_empty() => ColumnDefault::Identity {
            always: identity == "a",
        },
        // An identity column cannot be null, so a nullable serial keeps its default.
        Some(_) if serial == Some(true) && not_null => ColumnDefault::Identity { always: false },
        Some(expression) if !generated.is_empty() => ColumnDefault::Generated {
            expression,
            stored: generated == "s",
        },
        Some(expression) => ColumnDefault::Expression(expression),
        None => ColumnDefault::None,
    };
    Ok(ColumnDefinition {
        name: get(row, 0)?,
        type_name: get(row, 1)?,
        collation: get(row, 2)?,
        not_null,
        default,
        identity: options,
        comment: get(row, 8)?,
        // PostgreSQL keeps a column's check as a constraint of the table.
        check: None,
    })
}

pub(crate) async fn types(
    session: &mut PgSession,
    schema: &str,
) -> Result<Vec<TypeDefinition>, DriverError> {
    let mut types = Vec::new();
    for row in query(session, TYPES, &[&schema]).await? {
        let name: String = get(&row, 0)?;
        let kind = match get::<String>(&row, 1)?.as_str() {
            "d" => TypeKind::Domain {
                base_type: get(&row, 3)?,
                collation: get(&row, 4)?,
                default: get(&row, 5)?,
                not_null: get(&row, 6)?,
                checks: domain_checks(session, schema, &name).await?,
            },
            "e" => TypeKind::Enum {
                labels: get(&row, 7)?,
            },
            _ => TypeKind::Composite {
                attributes: attributes(session, schema, &name).await?,
            },
        };
        types.push(TypeDefinition {
            depends_on: get(&row, 2)?,
            name,
            kind,
        });
    }
    Ok(types)
}

async fn domain_checks(
    session: &mut PgSession,
    schema: &str,
    name: &str,
) -> Result<Vec<(String, String)>, DriverError> {
    query(session, DOMAIN_CHECKS, &[&schema, &name])
        .await?
        .iter()
        .map(|row| Ok((get(row, 0)?, get(row, 1)?)))
        .collect()
}

async fn attributes(
    session: &mut PgSession,
    schema: &str,
    name: &str,
) -> Result<Vec<TypeAttribute>, DriverError> {
    query(session, ATTRIBUTES, &[&schema, &name])
        .await?
        .iter()
        .map(|row| {
            Ok(TypeAttribute {
                name: get(row, 0)?,
                type_name: get(row, 1)?,
                collation: get(row, 2)?,
            })
        })
        .collect()
}
