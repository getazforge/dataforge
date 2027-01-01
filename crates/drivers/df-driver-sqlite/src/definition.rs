//! What a table has, as SQL that can be written back. SQLite's pragmas do not expose check
//! constraints or collations, so those are not read; `alter table` changes neither.

use df_driver_api::{
    ColumnDefault, ColumnDefinition, ConstraintDefinition, DriverError, IndexDefinition,
    TableDefinition,
};
use df_sql::lexer::TokenKind;
use df_sql::quote::{qualified, quoted_ident};
use df_sql::{Code, Dialect};

use crate::SqliteSession;
use crate::catalog::{describe_table, query, text};

const COLUMNS: &str = "\
select name, type, \"notnull\", dflt_value, hidden, pk from pragma_table_xinfo(?1, ?2)
where hidden <> 1 order by cid";

/// The actions of each foreign key, in the order [`describe_table`] lists them.
const ACTIONS: &str = "\
select on_delete, on_update from pragma_foreign_key_list(?1, ?2) where seq = 0 order by id";

/// The indexed terms; an expression has no name.
const INDEX_TERMS: &str = "\
select name, \"desc\" from pragma_index_xinfo(?1, ?2) where key = 1 order by seqno";

/// `None` when there is no such table.
pub(crate) async fn table(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
) -> Result<Option<TableDefinition>, DriverError> {
    let mut definition = TableDefinition {
        ordinary: true,
        ..TableDefinition::default()
    };
    let numbered = autoincrements(session, schema, table).await?;
    for row in query(session, COLUMNS, &[table, schema]).await? {
        let generated = matches!(text(&row, 4).as_str(), "2" | "3");
        let default = match row.get(3).cloned().flatten() {
            _ if generated => ColumnDefault::Generated {
                expression: String::new(),
                stored: text(&row, 4) == "3",
            },
            Some(expression) => ColumnDefault::Expression(expression),
            None if numbered && text(&row, 5) == "1" => ColumnDefault::Identity { always: false },
            None => ColumnDefault::None,
        };
        definition.columns.push(ColumnDefinition {
            name: text(&row, 0),
            type_name: text(&row, 1),
            not_null: text(&row, 2) != "0",
            default,
            ..ColumnDefinition::default()
        });
    }
    if definition.columns.is_empty() {
        return Ok(None);
    }
    constraints(session, schema, table, &mut definition).await?;
    definition.indexes = indexes(session, schema, table).await?;
    Ok(Some(definition))
}

/// Whether the table's key is `autoincrement`, which no pragma says. SQLite reserves the
/// word and takes it only after a primary key of one column.
async fn autoincrements(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
) -> Result<bool, DriverError> {
    let written = format!(
        "select sql from {}.sqlite_master where type = 'table' and name = ?1 collate nocase",
        quoted_ident(schema)
    );
    let rows = query(session, &written, &[table]).await?;
    Ok(rows.first().is_some_and(|row| {
        let statement = text(row, 0);
        let (code, _) = Code::read_as(Dialect::Sqlite, &statement);
        (0..code.len()).any(|at| code.is(at, "autoincrement"))
    }))
}

async fn constraints(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
    definition: &mut TableDefinition,
) -> Result<(), DriverError> {
    let details = describe_table(session, schema, table).await?;
    let quoted = |names: &[String]| {
        let names: Vec<_> = names.iter().map(|name| quoted_ident(name)).collect();
        names.join(", ")
    };
    for key in details.keys {
        let kind = if key.primary { "PRIMARY KEY" } else { "UNIQUE" };
        definition.constraints.push(ConstraintDefinition {
            definition: format!("{kind} ({})", quoted(&key.columns)),
            name: key.name,
            references: None,
        });
    }
    let actions = query(session, ACTIONS, &[table, schema]).await?;
    for (at, key) in details.foreign_keys.into_iter().enumerate() {
        let mut written = format!(
            "FOREIGN KEY ({}) REFERENCES {} ({})",
            quoted(&key.columns),
            qualified(&key.referenced_schema, &key.referenced_table),
            quoted(&key.referenced_columns)
        );
        if let Some(row) = actions.get(at) {
            for (event, column) in [("DELETE", 0), ("UPDATE", 1)] {
                let action = text(row, column);
                if action != "NO ACTION" {
                    written += &format!(" ON {event} {action}");
                }
            }
        }
        definition.constraints.push(ConstraintDefinition {
            name: key.name,
            definition: written,
            references: Some((key.referenced_schema, key.referenced_table)),
        });
    }
    Ok(())
}

async fn indexes(
    session: &mut SqliteSession,
    schema: &str,
    table: &str,
) -> Result<Vec<IndexDefinition>, DriverError> {
    // The indexes `create index` made: a key's own go with the key.
    let created = format!(
        "select l.name, l.\"unique\", l.partial, m.sql from pragma_index_list(?1, ?2) l \
         join {}.sqlite_master m on m.type = 'index' and m.name = l.name \
         where l.origin = 'c' order by l.name",
        quoted_ident(schema)
    );
    let mut indexes = Vec::new();
    for row in query(session, &created, &[table, schema]).await? {
        let name = text(&row, 0);
        let terms = query(session, INDEX_TERMS, &[&name, schema]).await?;
        let partial = text(&row, 2) == "1";
        // The pragmas do not say what an expression or a condition is.
        let elements = if partial || terms.iter().any(|term| text(term, 0).is_empty()) {
            written_elements(&text(&row, 3))
        } else {
            let terms: Vec<String> = terms
                .iter()
                .map(|term| {
                    let descending = if text(term, 1) == "1" { " desc" } else { "" };
                    format!("{}{descending}", quoted_ident(&text(term, 0)))
                })
                .collect();
            format!("({})", terms.join(", "))
        };
        indexes.push(IndexDefinition {
            schema: schema.to_owned(),
            name,
            table: table.to_owned(),
            unique: text(&row, 1) == "1",
            method: "btree".to_owned(),
            elements,
            comment: None,
            tablespace: None,
            clustered: false,
            replica_identity: false,
        });
    }
    Ok(indexes)
}

/// What follows the table in a `create index` statement.
fn written_elements(statement: &str) -> String {
    let (code, _) = Code::read_as(Dialect::Sqlite, statement);
    let open = (0..code.len()).find(|&at| code.kind(at) == Some(TokenKind::OpenParen));
    open.map_or_else(String::new, |open| {
        code.slice(open, code.len() - 1).to_owned()
    })
}
