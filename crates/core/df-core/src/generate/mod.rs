//! DDL generated from the catalog: the script of one table, of one view, or of a whole
//! schema.
//!
//! A schema script creates its types, then its sequences, so that column defaults can
//! read them, then its tables, so that no foreign key points to a table created later,
//! then their indexes, then the columns' ownership of sequences, then its views and
//! materialized views, each after the ones of the schema it reads. Sequences, tables and
//! materialized views come with their comments, and the last two with their indexes.
//! A partitioned table is directly followed by its partitions, each with only what it
//! adds to its parent. A partition is part of the script of its own schema: one that is
//! in another schema than its parent is only named in the parent's. So are foreign
//! tables, and the views that need them, in a note. Routines, triggers, the current values of sequences, the comments of types,
//! constraints and view columns, owners and grants are not part of it.
//!
//! On MySQL and MariaDB a schema is a database, and its script is another one: see `mysql_schema`.

mod mssql_view;
mod mysql;
mod mysql_schema;
#[cfg(test)]
mod mysql_schema_tests;
#[cfg(test)]
mod mysql_tests;
mod mysql_view;
pub(crate) mod order;
#[cfg(test)]
mod partition_tests;
mod read;
mod sequences;
mod sqlite_view;
pub(crate) mod table;
#[cfg(test)]
mod tests;
mod types;
mod view;

pub(crate) use mysql::attributes as mysql_attributes;
pub(crate) use read::read_tables;
pub use view::view_ddl;

use df_driver_api::{Engine, Session};

use crate::CoreError;
use crate::schema::{create_statement, postgres_only};

/// The script of one table and of its partitions, created in `target_schema`: the table's
/// own schema, or another one to copy it there. References to itself and its partitions
/// follow it; its types, the tables it points to and the table it is a partition of stay
/// where they are.
///
/// On MySQL the schema is the database, and a partitioned table is refused.
pub async fn table_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
    table: &str,
    target_schema: &str,
) -> Result<String, CoreError> {
    if !engine.speaks_mysql() {
        postgres_only(engine)?;
    }
    let definition = session
        .table_definition(schema, table)
        .await?
        .ok_or_else(|| CoreError::TableNotFound(format!("{schema}.{table}")))?;
    if engine.speaks_mysql() {
        let statement = mysql::statement(schema, table, &definition, target_schema)?;
        return Ok(script(&[statement]));
    }
    if !read::scriptable(&definition) {
        return Err(CoreError::NoDdl(format!("{schema}.{table}")));
    }
    let (tables, left_out) = read::read_tree(session, schema, table, definition).await?;
    let notes: String = left_out
        .iter()
        .map(|(schema, name)| note(schema, FOREIGN, name))
        .collect();
    let (names, definitions): (Vec<_>, Vec<_>) = read::in_tree_order(tables).into_iter().unzip();
    let statements = table::statements(&read::named(&names, definitions), target_schema);
    Ok(notes + &script(&statements))
}

/// The statement of one index.
pub(crate) async fn index_ddl(
    session: &mut dyn Session,
    schema: &str,
    index: &str,
) -> Result<String, CoreError> {
    let found = session
        .describe_index(schema, index)
        .await?
        .ok_or_else(|| CoreError::ObjectNotFound(format!("index {schema}.{index}")))?;
    Ok(script(&[create_statement(&found, schema, found.unique)]))
}

/// The script of one sequence, with its comment and the column it is dropped with. One
/// that an identity or serial column creates is part of its table's.
pub(crate) async fn sequence_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
    sequence: &str,
) -> Result<String, CoreError> {
    let found = session
        .sequence_definitions(schema)
        .await?
        .into_iter()
        .find(|found| found.name == sequence)
        .ok_or_else(|| CoreError::ObjectNotFound(format!("sequence {schema}.{sequence}")))?;
    if engine.speaks_mysql() {
        return Ok(script(&[mysql_schema::sequence(schema, &found)]));
    }
    let owner = found.owned_by.as_ref().map(|(table, column)| {
        df_sql::ddl::alter_sequence_owned_by(schema, sequence, table, column)
    });
    let mut statements = sequences::statements(std::slice::from_ref(&found));
    statements.extend(owner);
    Ok(script(&statements))
}

/// The script that recreates `schema` on a database that does not have it. On MySQL the
/// schema is the database, and the script recreates it on a server that does not have it.
pub async fn schema_ddl(
    engine: Engine,
    session: &mut dyn Session,
    schema: &str,
) -> Result<String, CoreError> {
    if engine.speaks_mysql() {
        return mysql_schema::script_of(session, schema).await;
    }
    postgres_only(engine)?;
    let types = session.type_definitions(schema).await?;
    let sequences = session.sequence_definitions(schema).await?;
    let objects = session.list_schema(schema).await?;
    let (tables, left_out) = read::read_schema(session, schema, &objects.tables).await?;
    let elsewhere: String = tables
        .values()
        .flat_map(|definition| &definition.partitions)
        .filter(|(other, _)| other != schema)
        .map(|(other, name)| note(other, "a partition in another schema", name))
        .collect();
    let (names, definitions): (Vec<_>, Vec<_>) = read::in_tree_order(tables).into_iter().unzip();
    let tables = read::named(&names, definitions);

    let mut statements = vec![df_sql::ddl::create_schema(schema)];
    statements.extend(types::statements(schema, &types));
    statements.extend(sequences::statements(&sequences));
    statements.extend(table::statements(&tables, schema));
    statements.extend(sequences::ownership(&sequences, &tables));
    let views = [objects.views, objects.materialized_views].concat();
    let views = view::schema_statements(session, schema, &views, &left_out).await?;
    statements.extend(views.statements);

    let tables_left_out = left_out.iter().map(|name| note(schema, FOREIGN, name));
    let views_left_out = views.left_out.iter().map(|(name, read)| {
        let read = df_sql::quote::qualified(schema, read);
        note(
            schema,
            &format!("reads {read}, which is not included"),
            name,
        )
    });
    let notes: String = tables_left_out.chain(views_left_out).collect();
    Ok(notes + &elsewhere + &script(&statements))
}

/// Why a table is left out of a script.
const FOREIGN: &str = "a foreign table";

/// A comment line about an object the script leaves out. A name or reason cannot end it.
fn note(schema: &str, reason: &str, name: &str) -> String {
    let name = df_sql::quote::qualified(schema, name);
    comment(&format!("not included, {reason}: {name}"))
}

fn comment(line: &str) -> String {
    format!("-- {}\n", line.replace(['\r', '\n'], " "))
}

pub(crate) fn script(statements: &[String]) -> String {
    statements
        .iter()
        .map(|statement| format!("{statement};\n"))
        .collect()
}
