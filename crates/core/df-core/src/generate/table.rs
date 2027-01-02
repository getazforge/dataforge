//! Table, comment and index statements from their definitions.

use std::ops::Range;

use df_driver_api::{ColumnDefault, ColumnDefinition, ConstraintDefinition, TableDefinition};
use df_sql::ddl::{self, Column, Constraint, Identity, Partitioning, TableDesign};
use df_sql::quote::{ident, qualified};

use super::order::dependency_order;
use crate::schema::{create_statement, read_identity};

/// A table of the script, under the schema it was read from.
pub struct Named<'a> {
    pub schema: &'a str,
    pub name: &'a str,
    pub definition: TableDefinition,
}

/// Creates `tables` in `target_schema`. When the first of them is already there, each
/// stays in its own schema, as a partition may live in another one than its parent. Each
/// partitioned table is directly followed by its partitions, and they are created
/// together.
///
/// Each table comes with its comments and unique indexes (a later foreign key may need
/// one), then the foreign keys that close a cycle, then the other indexes. A partitioned
/// table and a partition have all their indexes at once.
pub fn statements(tables: &[Named<'_>], target_schema: &str) -> Vec<String> {
    let script = Script {
        tables,
        stays: tables.first().is_some_and(|t| t.schema == target_schema),
        target_schema,
    };
    let trees = script.trees();
    let dependencies: Vec<Vec<usize>> = trees
        .iter()
        .map(|members| {
            members
                .clone()
                .flat_map(|table| &tables[table].definition.constraints)
                .filter_map(|c| script.referenced(c))
                .filter_map(|table| trees.iter().position(|tree| tree.contains(&table)))
                .collect()
        })
        .collect();

    let mut created = vec![false; tables.len()];
    let (mut statements, mut later_keys, mut indexes) = (Vec::new(), Vec::new(), Vec::new());
    let order = dependency_order(&dependencies);
    for index in order.into_iter().flat_map(|tree| trees[tree].clone()) {
        let table = &tables[index];
        let definition = &table.definition;
        let schema = script.target(table);
        created[index] = true;
        let (inline, deferred): (Vec<_>, Vec<_>) = definition.constraints.iter().partition(|c| {
            script
                .referenced(c)
                .is_none_or(|referenced| created[referenced])
        });

        statements.push(ddl::create_partitioned_table(
            &TableDesign {
                schema: schema.to_owned(),
                table: table.name.to_owned(),
                columns: columns(definition),
                constraints: inline.into_iter().map(|c| script.constraint(c)).collect(),
                ..TableDesign::default()
            },
            &Partitioning {
                by: definition.partition_key.clone(),
                of: script.partition_of(table),
            },
        ));
        statements.extend(comments(table, schema));
        later_keys.extend(
            deferred
                .into_iter()
                .map(|key| ddl::add_constraint(schema, table.name, &script.constraint(key))),
        );
        let in_a_tree = definition.partition_key.is_some() || definition.partition_of.is_some();
        for found in &definition.indexes {
            let statement = create_statement(found, schema, found.unique);
            if found.unique || in_a_tree {
                statements.push(statement);
            } else {
                indexes.push(statement);
            }
        }
    }
    statements.extend(later_keys);
    statements.extend(indexes);
    statements
}

/// The tables being scripted and where they go.
struct Script<'a> {
    tables: &'a [Named<'a>],
    stays: bool,
    target_schema: &'a str,
}

impl Script<'_> {
    fn target<'t>(&'t self, table: &Named<'t>) -> &'t str {
        if self.stays {
            table.schema
        } else {
            self.target_schema
        }
    }

    fn position(&self, schema: &str, name: &str) -> Option<usize> {
        self.tables
            .iter()
            .position(|t| t.schema == schema && t.name == name)
    }

    /// The table of the script a foreign key points to.
    fn referenced(&self, constraint: &ConstraintDefinition) -> Option<usize> {
        let (schema, name) = constraint.references.as_ref()?;
        self.position(schema, name)
    }

    /// The tables as ranges: one that is not a partition of an earlier one, with the
    /// partitions that follow it.
    fn trees(&self) -> Vec<Range<usize>> {
        let mut trees: Vec<Range<usize>> = Vec::new();
        for (index, table) in self.tables.iter().enumerate() {
            let parent = table.definition.partition_of.as_ref();
            let parent = parent.and_then(|p| self.position(&p.schema, &p.table));
            match trees.last_mut() {
                Some(tree) if parent.is_some_and(|parent| tree.contains(&parent)) => {
                    tree.end = index + 1;
                }
                _ => trees.push(index..index + 1),
            }
        }
        trees
    }

    /// A partition follows a parent that is part of the script.
    fn partition_of(&self, table: &Named<'_>) -> Option<ddl::PartitionOf> {
        let parent = table.definition.partition_of.as_ref()?;
        let schema = match self.position(&parent.schema, &parent.table) {
            Some(found) => self.target(&self.tables[found]),
            None => &parent.schema,
        };
        Some(ddl::PartitionOf {
            schema: schema.to_owned(),
            table: parent.table.clone(),
            bound: parent.bound.clone(),
        })
    }

    /// A foreign key to a table of the script follows it to its new schema.
    fn constraint(&self, found: &ConstraintDefinition) -> Constraint {
        let moved = self.referenced(found).map(|index| &self.tables[index]);
        let definition = match moved {
            Some(table) if self.target(table) != table.schema => {
                // The server leaves the schema out when it is in the session's search path.
                let target = format!(" REFERENCES {}(", qualified(self.target(table), table.name));
                let full = format!(" REFERENCES {}(", qualified(table.schema, table.name));
                let bare = format!(" REFERENCES {}(", ident(table.name));
                let source = if found.definition.contains(&full) {
                    full
                } else {
                    bare
                };
                found.definition.replacen(&source, &target, 1)
            }
            _ => found.definition.clone(),
        };
        Constraint {
            name: found.name.clone(),
            definition,
        }
    }
}

/// A partition lists only the columns it adds a clause to.
fn columns(definition: &TableDefinition) -> Vec<Column> {
    if definition.partition_of.is_none() {
        return definition.columns.iter().map(column).collect();
    }
    definition
        .columns
        .iter()
        .filter_map(|column| {
            let clause = default_clause(column);
            (clause.is_some() || column.not_null).then(|| Column {
                name: column.name.clone(),
                data_type: clause.unwrap_or_default(),
                not_null: column.not_null,
            })
        })
        .collect()
}

/// The table's comment, then its columns' in column order.
fn comments(table: &Named<'_>, target_schema: &str) -> Vec<String> {
    let definition = &table.definition;
    let own = definition
        .comment
        .as_deref()
        .map(|comment| ddl::comment_on_table(target_schema, table.name, comment));
    let columns = definition.columns.iter().filter_map(|column| {
        let comment = column.comment.as_deref()?;
        let name = &column.name;
        Some(ddl::comment_on_column(
            target_schema,
            table.name,
            name,
            comment,
        ))
    });
    own.into_iter().chain(columns).collect()
}

pub(crate) fn type_clause(column: &ColumnDefinition) -> String {
    match &column.collation {
        Some(collation) => format!("{} collate {collation}", column.type_name),
        None => column.type_name.clone(),
    }
}

/// The builder takes a column's type as SQL, so what follows the type goes with it.
pub(crate) fn column(column: &ColumnDefinition) -> Column {
    let mut data_type = type_clause(column);
    if let Some(clause) = default_clause(column) {
        data_type.push(' ');
        data_type.push_str(&clause);
    }
    Column {
        name: column.name.clone(),
        data_type,
        not_null: column.not_null,
    }
}

fn default_clause(column: &ColumnDefinition) -> Option<String> {
    match &column.default {
        ColumnDefault::None => None,
        ColumnDefault::Expression(expression) => Some(format!("default {expression}")),
        ColumnDefault::Generated { expression, stored } => {
            let storage = if *stored { "stored" } else { "virtual" };
            Some(format!("generated always as ({expression}) {storage}"))
        }
        ColumnDefault::Identity { .. } => {
            chosen_identity(column).map(|identity| ddl::identity_clause(&identity))
        }
    }
}

/// The identity of `column`, blank where it has what PostgreSQL picks for a new column of
/// its type: numbers up from 1, or down from -1, as far as the type goes.
fn chosen_identity(column: &ColumnDefinition) -> Option<Identity> {
    let mut identity = read_identity(column)?;
    let Some(options) = &column.identity else {
        return Some(identity);
    };
    let (least, greatest) = match column.type_name.as_str() {
        "smallint" => (i16::MIN.into(), i16::MAX.into()),
        "integer" => (i32::MIN.into(), i32::MAX.into()),
        _ => (i64::MIN.into(), i64::MAX.into()),
    };
    let up = options.step > 0;
    let picked: (i128, i128) = if up { (1, greatest) } else { (least, -1) };
    let (minimum, maximum) = options.bounds.unwrap_or(picked);
    let first = if up { minimum } else { maximum };
    for (text, value, picked) in [
        (&mut identity.start, options.start, first),
        (&mut identity.step, options.step, 1),
        (&mut identity.minimum, minimum, picked.0),
        (&mut identity.maximum, maximum, picked.1),
    ] {
        if value == picked {
            text.clear();
        }
    }
    Some(identity)
}

#[cfg(test)]
mod tests;
