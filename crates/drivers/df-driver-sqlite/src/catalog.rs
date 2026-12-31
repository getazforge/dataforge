//! Catalog queries. SQLite's pragmas are read as table-valued functions, so that names
//! are bound as parameters and never quoted into the text.

use df_driver_api::{
    ColumnInfo, DriverError, ExecOutcome, ForeignKey, IndexInfo, KeyInfo, Param, ReferencingKey,
    Row, SchemaObjects, Session, TableDetails, TableEntry,
};

use crate::SqliteSession;

const LIST_SCHEMAS: &str = "\
select name from pragma_database_list where name <> 'temp' order by seq";

/// The names in each schema's `sqlite_master`, without SQLite's own tables and the
/// shadow tables of virtual ones.
const LIST_RELATIONS: &str = "\
select name, type from pragma_table_list
where schema = ?1 and type in ('table', 'view', 'virtual')
  and name not like 'sqlite\\_%' escape '\\'
order by name";

/// `table_info` with generated columns too; `hidden = 1` marks a virtual table's own.
const COLUMNS: &str = "\
select name, type, \"notnull\", pk from pragma_table_xinfo(?1, ?2)
where hidden <> 1 order by cid";

const FOREIGN_KEYS: &str = "\
select id, \"table\", \"from\", \"to\" from pragma_foreign_key_list(?1, ?2) order by id, seq";

/// The tables of a schema with a foreign key to one of its tables: a key never leaves its
/// schema.
const REFERENCING_TABLES: &str = "\
select distinct t.name from pragma_table_list t, pragma_foreign_key_list(t.name, t.schema) f
where t.schema = ?1 collate nocase and t.type = 'table' and f.\"table\" = ?2 collate nocase
order by t.name";

const INDEXES: &str = "\
select name, \"unique\", origin from pragma_index_list(?1, ?2) order by name";

const INDEX_COLUMNS: &str = "\
select name from pragma_index_info(?1, ?2) order by seqno";

/// `wr` marks a `without rowid` table. SQLite compares names without case.
const TABLE_KIND: &str = "\
select type, wr from pragma_table_list
where schema = ?1 collate nocase and name = ?2 collate nocase";

/// The names of the hidden rowid; a real column of one of them hides it under that name.
const ROWID_NAMES: [&str; 3] = ["rowid", "_rowid_", "oid"];

pub(crate) async fn list_schemas(session: &mut SqliteSession) -> Result<Vec<String>, DriverError> {
    let rows = query(session, LIST_SCHEMAS, &[]).await?;
    Ok(rows.iter().map(|row| text(row, 0)).collect())
}

pub(crate) async fn list_schema(
    session: &mut SqliteSession,
    schema: &str,
) -> Result<SchemaObjects, DriverError> {
    let mut objects = SchemaObjects::default();
    for row in query(session, LIST_RELATIONS, &[schema]).await? {
        let name = text(&row, 0);
        if text(&row, 1) == "view" {
            objects.views.push(name);
        } else {
            objects.tables.push(TableEntry {
                name,
                ..TableEntry::default()
            });
        }
    }
    Ok(objects)
}

/// SQLite does not expose constraint names: a key takes its index's name, and a foreign
/// key one made from the table and its number.
pub(crate) async fn describe_table(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
) -> Result<TableDetails, DriverError> {
    let columns = query(session, COLUMNS, &[table, schema]).await?;
    let primary = primary_key(&columns);
    let mut details = TableDetails::default();
    let mut primary_index = None;
    for row in query(session, INDEXES, &[table, schema]).await? {
        let (name, unique, origin) = (text(&row, 0), text(&row, 1) == "1", text(&row, 2));
        match origin.as_str() {
            "pk" => primary_index = Some(name.clone()),
            "u" => details.keys.push(KeyInfo {
                name: name.clone(),
                columns: index_columns(session, schema, &name).await?,
                primary: false,
            }),
            _ => {}
        }
        details.indexes.push(IndexInfo { name, unique });
    }
    // A primary key without an index is the rowid itself, which is never null. Other
    // primary key columns do take nulls unless declared `not null`.
    let rowid_column = match (&primary_index, primary.as_slice()) {
        (None, [only]) => Some(only.clone()),
        _ => None,
    };
    for row in &columns {
        let name = text(row, 0);
        details.columns.push(ColumnInfo {
            nullable: text(row, 2) == "0" && rowid_column.as_ref() != Some(&name),
            type_name: text(row, 1),
            name,
            enum_labels: Vec::new(),
        });
    }
    if !primary.is_empty() {
        details.keys.push(KeyInfo {
            name: primary_index.unwrap_or_else(|| "primary".to_owned()),
            columns: primary,
            primary: true,
        });
    }
    details.foreign_keys = foreign_keys(session, schema, table).await?;
    details.row_locator = row_locator(session, schema, table, &columns).await?;
    Ok(details)
}

/// The name that selects the rowid of `table`, whose [`COLUMNS`] rows are `columns`.
/// Only an ordinary table has one: not a view, a virtual table or `without rowid`.
async fn row_locator(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
    columns: &[Row],
) -> Result<Option<String>, DriverError> {
    let kind = query(session, TABLE_KIND, &[schema, table]).await?;
    if !kind
        .iter()
        .any(|row| text(row, 0) == "table" && text(row, 1) == "0")
    {
        return Ok(None);
    }
    let free = ROWID_NAMES.into_iter().find(|name| {
        !columns
            .iter()
            .any(|column| text(column, 0).eq_ignore_ascii_case(name))
    });
    Ok(free.map(str::to_owned))
}

/// The primary key's columns in key order, from the rows of [`COLUMNS`].
fn primary_key(columns: &[Row]) -> Vec<String> {
    let mut key: Vec<(u32, String)> = columns
        .iter()
        .filter_map(|row| Some((text(row, 3).parse().ok()?, text(row, 0))))
        .filter(|&(position, _)| position > 0)
        .collect();
    key.sort();
    key.into_iter().map(|(_, name)| name).collect()
}

async fn index_columns(
    session: &mut SqliteSession,
    schema: &str,
    index: &str,
) -> Result<Vec<String>, DriverError> {
    let rows = query(session, INDEX_COLUMNS, &[index, schema]).await?;
    Ok(rows.iter().map(|row| text(row, 0)).collect())
}

async fn foreign_keys(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
) -> Result<Vec<ForeignKey>, DriverError> {
    let mut keys: Vec<ForeignKey> = Vec::new();
    let mut current = None;
    for row in query(session, FOREIGN_KEYS, &[table, schema]).await? {
        let id = text(&row, 0);
        if current.as_ref() != Some(&id) {
            keys.push(ForeignKey {
                name: format!("{table}_fk{id}"),
                columns: Vec::new(),
                referenced_schema: schema.to_owned(),
                referenced_table: text(&row, 1),
                referenced_columns: Vec::new(),
            });
            current = Some(id);
        }
        if let Some(key) = keys.last_mut() {
            key.columns.push(text(&row, 2));
            key.referenced_columns.extend(row.get(3).cloned().flatten());
        }
    }
    // `references parent` without columns means the parent's primary key.
    for key in &mut keys {
        if key.referenced_columns.is_empty() {
            let parent = query(session, COLUMNS, &[&key.referenced_table, schema]).await?;
            key.referenced_columns = primary_key(&parent);
        }
    }
    Ok(keys)
}

pub(crate) async fn referencing_keys(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
) -> Result<Vec<ReferencingKey>, DriverError> {
    let mut found = Vec::new();
    for row in query(session, REFERENCING_TABLES, &[schema, table]).await? {
        let from = text(&row, 0);
        for key in foreign_keys(session, schema, &from).await? {
            if key.referenced_table.eq_ignore_ascii_case(table) {
                found.push(ReferencingKey {
                    schema: schema.to_owned(),
                    table: from.clone(),
                    key,
                });
            }
        }
    }
    Ok(found)
}

/// A catalog statement is run and recorded like any other.
pub(crate) async fn query(
    session: &mut SqliteSession,
    sql: &str,
    params: &[&str],
) -> Result<Vec<Row>, DriverError> {
    let params: Vec<_> = params
        .iter()
        .map(|&p| Some(Param::Text(p.to_owned())))
        .collect();
    match session
        .execute_with_params(sql, &params, usize::MAX)
        .await?
    {
        ExecOutcome::Rows(set) => Ok(set.rows),
        ExecOutcome::Command { .. } => Ok(Vec::new()),
    }
}

/// A cell of a catalog row; NULL reads as empty.
pub(crate) fn text(row: &Row, index: usize) -> String {
    row.get(index).cloned().flatten().unwrap_or_default()
}
