//! Matching by name. Differences come in the order of the origin's tables, columns and
//! indexes, then what only the target has.

use df_driver_api::{ColumnDefinition, IndexDefinition, TableDefinition};

use super::{ComparedTable, Difference};

pub(super) fn differences(
    origin: &[(String, TableDefinition)],
    target: &[(String, TableDefinition)],
) -> Vec<Difference> {
    let mut found = Vec::new();
    for (table, wanted) in origin {
        match target.iter().find(|(name, _)| name == table) {
            Some((_, current)) => {
                columns(table, &wanted.columns, &current.columns, &mut found);
                indexes(table, &wanted.indexes, &current.indexes, &mut found);
            }
            None => found.push(Difference::MissingTable {
                table: table.clone(),
                definition: wanted.clone(),
            }),
        }
    }
    let extra = target
        .iter()
        .filter(|(name, _)| !origin.iter().any(|(other, _)| other == name));
    found.extend(extra.map(|(table, definition)| Difference::ExtraTable {
        table: table.clone(),
        definition: definition.clone(),
    }));
    found
}

/// Puts the two sides of each table together.
pub(super) fn paired(
    origin: Vec<(String, TableDefinition)>,
    mut target: Vec<(String, TableDefinition)>,
) -> Vec<ComparedTable> {
    let mut tables: Vec<_> = origin
        .into_iter()
        .map(|(name, definition)| {
            let same = target.iter().position(|(other, _)| *other == name);
            ComparedTable {
                target: same.map(|at| target.remove(at).1),
                origin: Some(definition),
                name,
            }
        })
        .collect();
    tables.extend(target.into_iter().map(|(name, definition)| ComparedTable {
        name,
        origin: None,
        target: Some(definition),
    }));
    tables
}

fn columns(
    table: &str,
    origin: &[ColumnDefinition],
    target: &[ColumnDefinition],
    found: &mut Vec<Difference>,
) {
    let table = || table.to_owned();
    for wanted in origin {
        let Some(current) = target.iter().find(|c| c.name == wanted.name) else {
            found.push(Difference::MissingColumn {
                table: table(),
                column: wanted.clone(),
            });
            continue;
        };
        if (&wanted.type_name, &wanted.collation) != (&current.type_name, &current.collation) {
            found.push(Difference::ColumnType {
                table: table(),
                column: wanted.clone(),
            });
        }
        if wanted.default != current.default {
            found.push(Difference::Default {
                table: table(),
                name: wanted.name.clone(),
                from: current.default.clone(),
                to: wanted.default.clone(),
            });
        }
        if wanted.not_null != current.not_null {
            found.push(Difference::Nullability {
                table: table(),
                name: wanted.name.clone(),
                not_null: wanted.not_null,
            });
        }
    }
    let extra = target
        .iter()
        .filter(|c| !origin.iter().any(|other| other.name == c.name));
    found.extend(extra.map(|column| Difference::ExtraColumn {
        table: table(),
        name: column.name.clone(),
    }));
}

fn indexes(
    table: &str,
    origin: &[IndexDefinition],
    target: &[IndexDefinition],
    found: &mut Vec<Difference>,
) {
    let table = || table.to_owned();
    for wanted in origin {
        match target.iter().find(|i| i.name == wanted.name) {
            None => found.push(Difference::MissingIndex {
                table: table(),
                index: wanted.clone(),
            }),
            Some(current) if definition(current) != definition(wanted) => {
                found.push(Difference::ChangedIndex {
                    table: table(),
                    index: wanted.clone(),
                });
            }
            Some(_) => {}
        }
    }
    let extra = target
        .iter()
        .filter(|i| !origin.iter().any(|other| other.name == i.name));
    found.extend(extra.map(|index| Difference::ExtraIndex {
        table: table(),
        name: index.name.clone(),
    }));
}

/// What an index is made of. Its comment, tablespace and table settings are not compared.
fn definition(index: &IndexDefinition) -> (bool, &str, &str) {
    (index.unique, &index.method, &index.elements)
}
