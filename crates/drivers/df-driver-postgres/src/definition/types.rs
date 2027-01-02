//! The domains, composite types and enums of a schema.

use df_driver_api::{DriverError, TypeAttribute, TypeDefinition, TypeKind};

use crate::PgSession;
use crate::catalog::{get, query};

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
