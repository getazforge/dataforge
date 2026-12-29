//! The keys, checks, foreign keys and indexes of a definition.

use df_driver_api::{ConstraintDefinition, DriverError, IndexDefinition, Row, TableDefinition};
use df_sql::ddl::mysql::literal;
use df_sql::quote::mysql_ident;

use crate::MySqlSession;
use crate::catalog::{flag, query, text};
use crate::describe;
use crate::flavor::Flavor;

/// One index, with its parts written as SQL.
struct Index {
    name: String,
    unique: bool,
    /// The columns, for an index on columns alone.
    columns: Vec<String>,
    parts: Vec<String>,
    method: String,
    comment: Option<String>,
    visible: bool,
}

/// Fills the constraints, keys before checks before foreign keys, and the indexes that
/// no constraint creates by itself.
pub(super) async fn read(
    session: &mut MySqlSession,
    schema: &str,
    table: &str,
    definition: &mut TableDefinition,
) -> Result<(), DriverError> {
    let flavor = session.flavor;
    let params = describe::params(schema, table);
    let mut indexes = Vec::new();
    for row in describe::index_parts(session, &params).await? {
        add_index_part(&mut indexes, &row, flavor);
    }
    let keys = describe::keys(session, &params).await?;
    for key in &keys {
        // A key's parts, prefixes included, are those of the index of its name.
        let Some(index) = indexes.iter().find(|index| index.name == key.name) else {
            continue;
        };
        let kind = if key.primary { "PRIMARY KEY" } else { "UNIQUE" };
        definition.constraints.push(ConstraintDefinition {
            name: key.name.clone(),
            definition: key_definition(kind, index, flavor),
            references: None,
        });
    }
    for row in query(session, flavor.checks(), &params).await? {
        let name = text(&row, 0);
        let condition = flavor.expression(&text(&row, 1)).into_owned();
        // A check that is part of a column has the column's name.
        if flag(&row, 3) {
            let column = definition.columns.iter_mut().find(|c| c.name == name);
            if let Some(column) = column {
                column.check = Some(condition);
                continue;
            }
        }
        let enforced = if flag(&row, 2) { "" } else { " NOT ENFORCED" };
        definition.constraints.push(ConstraintDefinition {
            name,
            definition: format!("CHECK ({condition}){enforced}"),
            references: None,
        });
    }
    let foreign_keys = foreign_keys(&describe::foreign_keys(session, &params).await?, flavor);
    indexes.retain(|index| {
        let key = keys.iter().any(|key| key.name == index.name);
        // MySQL creates an index of a foreign key's name and columns for it.
        let for_foreign_key = foreign_keys.iter().any(|(constraint, columns)| {
            constraint.name == index.name && *columns == index.columns && !index.unique
        });
        !key && !for_foreign_key
    });
    definition
        .constraints
        .extend(foreign_keys.into_iter().map(|(constraint, _)| constraint));
    definition.indexes = indexes
        .into_iter()
        .map(|index| index_definition(schema, table, index, flavor))
        .collect();
    Ok(())
}

/// A key is its index too, so what the index has besides its parts is said here.
fn key_definition(kind: &str, index: &Index, flavor: Flavor) -> String {
    let mut definition = format!("{kind} ({})", index.parts.join(", "));
    if let Some(comment) = &index.comment {
        definition += &format!(" COMMENT {}", literal(comment));
    }
    if !index.visible {
        definition += &format!(" {}", flavor.hidden_index());
    }
    definition
}

fn add_index_part(indexes: &mut Vec<Index>, row: &Row, flavor: Flavor) {
    let name = text(row, 0);
    let method = text(row, 6).to_ascii_lowercase();
    if indexes.last().is_none_or(|index| index.name != name) {
        indexes.push(Index {
            name,
            unique: flag(row, 1),
            columns: Vec::new(),
            parts: Vec::new(),
            method: method.clone(),
            comment: Some(text(row, 7)).filter(|comment| !comment.is_empty()),
            visible: flag(row, 8),
        });
    }
    let Some(index) = indexes.last_mut() else {
        return;
    };
    let column = text(row, 2);
    let mut part = if column.is_empty() {
        format!("({})", flavor.expression(&text(row, 5)))
    } else {
        index.columns.push(column.clone());
        mysql_ident(&column)
    };
    let prefix = text(row, 3);
    // A spatial index reports a prefix that cannot be written.
    if !prefix.is_empty() && method != "spatial" {
        part += &format!("({prefix})");
    }
    if flag(row, 4) {
        part += " desc";
    }
    index.parts.push(part);
}

/// Each foreign key as a constraint, with its columns.
fn foreign_keys(rows: &[Row], flavor: Flavor) -> Vec<(ConstraintDefinition, Vec<String>)> {
    rows.chunk_by(|a, b| text(a, 0) == text(b, 0))
        .map(|key| {
            let first = &key[0];
            let columns: Vec<String> = key.iter().map(|row| text(row, 1)).collect();
            let (schema, table) = (text(first, 2), text(first, 3));
            let referenced: Vec<String> = key.iter().map(|row| text(row, 4)).collect();
            let mut definition = format!(
                "FOREIGN KEY ({}) REFERENCES {}.{} ({})",
                quoted(&columns),
                mysql_ident(&schema),
                mysql_ident(&table),
                quoted(&referenced)
            );
            for (event, rule) in [("DELETE", text(first, 5)), ("UPDATE", text(first, 6))] {
                if rule != flavor.default_rule() {
                    definition += &format!(" ON {event} {rule}");
                }
            }
            let constraint = ConstraintDefinition {
                name: text(first, 0),
                definition,
                references: Some((schema, table)),
            };
            (constraint, columns)
        })
        .collect()
}

fn quoted(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|name| mysql_ident(name)).collect();
    names.join(", ")
}

fn index_definition(schema: &str, table: &str, index: Index, flavor: Flavor) -> IndexDefinition {
    let visibility = if index.visible {
        String::new()
    } else {
        format!(" {}", flavor.hidden_index())
    };
    IndexDefinition {
        schema: schema.to_owned(),
        name: index.name,
        table: table.to_owned(),
        unique: index.unique,
        method: index.method,
        elements: format!("({}){visibility}", index.parts.join(", ")),
        comment: index.comment,
        tablespace: None,
        clustered: false,
        replica_identity: false,
    }
}
