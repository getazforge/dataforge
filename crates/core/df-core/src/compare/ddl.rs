//! Applying DDL files to a schema: the same compare, with the files as the origin. The
//! files define only what they hold, so nothing else of the schema is proposed for
//! dropping: it is listed as not compared, with the reason.

use std::collections::BTreeSet;

use df_driver_api::{ColumnDefault, Engine, RoutineKind, Session, TableDefinition};

use super::read::{begin_read, end_read};
use super::{Comparison, Difference, NotCompared, diff};
use crate::ddl_source::{DdlSchema, DdlSource};
use crate::generate::read_tables;
use crate::{CoreError, TxState};

/// What `source` changes in `schema` of the database `session` is on.
pub async fn compare_ddl(
    source: &DdlSource,
    engine: Engine,
    session: &mut dyn Session,
    tx_state: TxState,
    schema: &str,
) -> Result<Comparison, CoreError> {
    let mut catalog = source.load(schema)?;
    begin_read(engine, session, tx_state, &[schema]).await?;
    let read = read_target(session, schema).await;
    let ended = end_read(session).await;
    let (mut tables, skipped, others) = read?;
    ended?;

    let defined = catalog.schemas.remove(schema).unwrap_or_default();
    let mut not_compared = catalog.not_loaded;
    for (other, found) in &catalog.schemas {
        not_compared.extend(found.tables.keys().map(|table| NotCompared {
            object: format!("table {other}.{table}"),
            reason: format!("the mapping is for schema {schema} only"),
        }));
    }
    not_compared.extend(others);
    not_compared.extend(skipped.iter().map(|table| NotCompared {
        object: format!("table {table}"),
        reason: "only ordinary tables are compared".to_owned(),
    }));
    let own_sequences = defined.sequences.iter();
    not_compared.extend(
        own_sequences
            .filter(|(_, sequence)| sequence.owned_by.is_none())
            .map(|(name, _)| NotCompared {
                object: format!("sequence {name} of the files"),
                reason: "structure compare does not compare sequences".to_owned(),
            }),
    );

    let DdlSchema {
        tables: defined, ..
    } = defined;
    // Neither missing nor extra on the other side.
    let mut left_out = skipped.clone();
    let mut origin = Vec::new();
    for (name, table) in defined {
        match table.incomplete {
            Some(reason) => {
                not_compared.push(NotCompared {
                    object: format!("table {name}"),
                    reason,
                });
                left_out.push(name);
            }
            None => origin.push((name, table.definition)),
        }
    }
    origin.retain(|(name, _)| !left_out.contains(name));
    tables.retain(|(name, _)| !left_out.contains(name));
    ignore_spelling(&mut origin, &tables);

    let mut differences = diff::differences(&origin, &tables);
    differences.retain(|difference| {
        let unread = match difference {
            Difference::ExtraTable { table, .. } => {
                Some((format!("table {table}"), "the DDL files do not define it"))
            }
            Difference::ExtraIndex { table, name } => Some((
                format!("index {name} of table {table}"),
                "the DDL files do not define it",
            )),
            Difference::ChangedIndex { index, .. } if !plain(&index.elements) => Some((
                format!("index {} of table {}", index.name, index.table),
                "the server may write its expression differently",
            )),
            _ => None,
        };
        let compared = unread.is_none();
        not_compared.extend(unread.map(|(object, reason)| NotCompared {
            object,
            reason: reason.to_owned(),
        }));
        compared
    });
    let mut tables = diff::paired(origin, tables);
    // The files say nothing of the others.
    tables.retain(|table| table.origin.is_some());
    Ok(Comparison {
        origin: schema.to_owned(),
        target: schema.to_owned(),
        tables,
        left_out: BTreeSet::new(),
        differences,
        skipped,
        not_compared,
    })
}

type Target = (
    Vec<(String, TableDefinition)>,
    Vec<String>,
    Vec<NotCompared>,
);

/// The schema's tables, the names of those that are not ordinary ones, and its objects
/// of the kinds a DDL data source does not load.
async fn read_target(session: &mut dyn Session, schema: &str) -> Result<Target, CoreError> {
    let (tables, skipped) = read_tables(session, schema).await?;
    let objects = session.list_schema(schema).await?;
    let sequences = session.sequence_definitions(schema).await?;
    let types = session.type_definitions(schema).await?;
    let unloaded = |object: String| NotCompared {
        object,
        reason: "the DDL data source does not load objects of this kind".to_owned(),
    };
    let routines = objects.routines.iter().map(|routine| {
        let kind = match routine.kind {
            RoutineKind::Function => "function",
            RoutineKind::Procedure => "procedure",
        };
        format!("{kind} {}({})", routine.name, routine.arguments)
    });
    let others = routines
        .chain(objects.views.iter().map(|name| format!("view {name}")))
        .chain(
            objects
                .materialized_views
                .iter()
                .map(|name| format!("materialized view {name}")),
        )
        .chain(sequences.iter().map(|s| format!("sequence {}", s.name)))
        .chain(types.iter().map(|t| format!("type {}", t.name)))
        .map(unloaded)
        .collect();
    Ok((tables, skipped, others))
}

/// A default that only differs from the server's in how it is written is the same one:
/// the server adds a cast to a literal and writes keywords its own way.
fn ignore_spelling(origin: &mut [(String, TableDefinition)], target: &[(String, TableDefinition)]) {
    for (name, definition) in origin {
        let Some((_, current)) = target.iter().find(|(other, _)| other == name) else {
            continue;
        };
        for column in &mut definition.columns {
            let Some(found) = current.columns.iter().find(|c| c.name == column.name) else {
                continue;
            };
            if let (ColumnDefault::Expression(wanted), ColumnDefault::Expression(has)) =
                (&column.default, &found.default)
                && spelled(wanted) == spelled(has)
            {
                column.default = found.default.clone();
            }
        }
    }
}

/// Without the casts of literals, and in lower case outside them.
fn spelled(expression: &str) -> String {
    let mut spelled = String::new();
    let mut tokens = df_sql::lexer::tokenize(expression);
    tokens.retain(|token| !token.kind.is_trivia());
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        let text = token.text(expression);
        if token.kind == df_sql::lexer::TokenKind::String {
            spelled.push_str(text);
            // `'a'::character varying`
            if tokens
                .get(i + 1..i + 3)
                .is_some_and(|colons| colons.iter().all(|t| t.text(expression) == ":"))
            {
                i += 3;
                while tokens
                    .get(i)
                    .is_some_and(|t| t.kind == df_sql::lexer::TokenKind::Word)
                {
                    i += 1;
                }
                continue;
            }
        } else {
            spelled.push_str(&text.to_ascii_lowercase());
        }
        i += 1;
    }
    spelled
}

/// Whether an index is on columns alone, which the server writes as they are written.
fn plain(elements: &str) -> bool {
    elements
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .is_some_and(|inner| {
            inner
                .chars()
                .all(|c| c.is_alphanumeric() || " _,\"".contains(c))
        })
}
