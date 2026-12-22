//! Table and index statements from their definitions.

use df_driver_api::{ColumnDefault, ColumnDefinition, ConstraintDefinition, TableDefinition};
use df_sql::ddl::{self, Column, Constraint, TableDesign};
use df_sql::quote::{ident, qualified};

use super::order::dependency_order;

/// A table of the script, under the schema it was read from.
pub struct Named<'a> {
    pub schema: &'a str,
    pub name: &'a str,
    pub definition: TableDefinition,
}

/// Creates `tables` in `target_schema`: each table with its unique indexes (a later
/// foreign key may need one), then the foreign keys that close a cycle, then the other
/// indexes.
pub fn statements(tables: &[Named<'_>], target_schema: &str) -> Vec<String> {
    let position = |constraint: &ConstraintDefinition| {
        let (schema, name) = constraint.references.as_ref()?;
        tables
            .iter()
            .position(|t| t.schema == schema && t.name == name)
    };
    let dependencies: Vec<Vec<usize>> = tables
        .iter()
        .map(|table| {
            let constraints = table.definition.constraints.iter();
            constraints.filter_map(position).collect()
        })
        .collect();

    let mut created = vec![false; tables.len()];
    let (mut statements, mut later_keys, mut indexes) = (Vec::new(), Vec::new(), Vec::new());
    for index in dependency_order(&dependencies) {
        let table = &tables[index];
        created[index] = true;
        let (inline, deferred): (Vec<_>, Vec<_>) = table
            .definition
            .constraints
            .iter()
            .partition(|c| position(c).is_none_or(|referenced| created[referenced]));

        statements.push(ddl::create_table(&TableDesign {
            schema: target_schema.to_owned(),
            table: table.name.to_owned(),
            columns: table.definition.columns.iter().map(column).collect(),
            constraints: inline
                .into_iter()
                .map(|c| constraint(table, c, target_schema))
                .collect(),
            ..TableDesign::default()
        }));
        later_keys.extend(deferred.into_iter().map(|key| {
            let key = constraint(table, key, target_schema);
            ddl::add_constraint(target_schema, table.name, &key)
        }));
        for found in &table.definition.indexes {
            let statement = retarget_index(&found.statement, table, target_schema);
            if found.unique {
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

pub(crate) fn type_clause(column: &ColumnDefinition) -> String {
    match &column.collation {
        Some(collation) => format!("{} collate {collation}", column.type_name),
        None => column.type_name.clone(),
    }
}

/// The builder takes a column's type as SQL, so what follows the type goes with it.
pub(crate) fn column(column: &ColumnDefinition) -> Column {
    let mut data_type = type_clause(column);
    match &column.default {
        ColumnDefault::None => {}
        ColumnDefault::Expression(expression) => {
            data_type.push_str(&format!(" default {expression}"));
        }
        ColumnDefault::Generated { expression, stored } => {
            let storage = if *stored { "stored" } else { "virtual" };
            data_type.push_str(&format!(" generated always as ({expression}) {storage}"));
        }
        ColumnDefault::Identity { always } => {
            let when = if *always { "always" } else { "by default" };
            data_type.push_str(&format!(" generated {when} as identity"));
        }
    }
    Column {
        name: column.name.clone(),
        data_type,
        not_null: column.not_null,
    }
}

/// A foreign key of the table to itself follows the table to `target_schema`.
fn constraint(table: &Named<'_>, found: &ConstraintDefinition, target_schema: &str) -> Constraint {
    let itself = found
        .references
        .as_ref()
        .is_some_and(|(schema, name)| schema == table.schema && name == table.name);
    let definition = if itself && target_schema != table.schema {
        // The server leaves the schema out when it is in the session's search path.
        let target = format!(" REFERENCES {}(", qualified(target_schema, table.name));
        let full = format!(" REFERENCES {}(", qualified(table.schema, table.name));
        let bare = format!(" REFERENCES {}(", ident(table.name));
        let source = if found.definition.contains(&full) {
            full
        } else {
            bare
        };
        found.definition.replacen(&source, &target, 1)
    } else {
        found.definition.clone()
    };
    Constraint {
        name: found.name.clone(),
        definition,
    }
}

fn retarget_index(statement: &str, table: &Named<'_>, target_schema: &str) -> String {
    let source = format!(" ON {} ", qualified(table.schema, table.name));
    let target = format!(" ON {} ", qualified(target_schema, table.name));
    statement.replacen(&source, &target, 1)
}

#[cfg(test)]
mod tests;
