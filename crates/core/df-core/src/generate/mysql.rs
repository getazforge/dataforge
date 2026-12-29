//! A MySQL table as the one statement that creates it, indexes and comment included.
//! Its storage engine, its own default collation, the current `auto_increment` value,
//! triggers and grants are not part of it.

use df_driver_api::{ColumnDefault, ColumnDefinition, ConstraintDefinition, TableDefinition};
use df_sql::ddl::mysql::{
    ColumnAttributes, ColumnValue, TableIndex, column, create_table_with_indexes,
};
use df_sql::ddl::{Constraint, TableDesign};
use df_sql::quote::mysql_ident;

use crate::CoreError;

/// Creates `table` of `schema` in `target_schema`. A view or a partitioned table is
/// refused.
pub(super) fn statement(
    schema: &str,
    table: &str,
    definition: &TableDefinition,
    target_schema: &str,
) -> Result<String, CoreError> {
    if !definition.ordinary {
        return Err(CoreError::NotAPlainTable(format!("{schema}.{table}")));
    }
    let columns = definition
        .columns
        .iter()
        .map(|found| column(&found.name, &found.type_name, &attributes(found)));
    let constraints = definition
        .constraints
        .iter()
        .map(|found| constraint(found, (schema, table), target_schema));
    let design = TableDesign {
        schema: target_schema.to_owned(),
        table: table.to_owned(),
        columns: columns.collect(),
        constraints: constraints.collect(),
        ..TableDesign::default()
    };
    let indexes: Vec<TableIndex> = definition
        .indexes
        .iter()
        .map(|index| TableIndex {
            name: index.name.clone(),
            unique: index.unique,
            method: index.method.clone(),
            elements: index.elements.clone(),
            comment: index.comment.clone(),
        })
        .collect();
    let comment = definition.comment.as_deref();
    Ok(create_table_with_indexes(&design, &indexes, comment))
}

/// A foreign key of the table to itself follows it to its new database; any other one
/// keeps pointing where it did.
fn constraint(
    found: &ConstraintDefinition,
    (schema, table): (&str, &str),
    target_schema: &str,
) -> Constraint {
    let to_itself = found
        .references
        .as_ref()
        .is_some_and(|(other, name)| other == schema && name == table);
    let references = |schema: &str| {
        format!(
            " REFERENCES {}.{} (",
            mysql_ident(schema),
            mysql_ident(table)
        )
    };
    let definition = if to_itself {
        found
            .definition
            .replacen(&references(schema), &references(target_schema), 1)
    } else {
        found.definition.clone()
    };
    Constraint {
        name: found.name.clone(),
        definition,
    }
}

/// What a column has besides its name and type.
pub(crate) fn attributes(column: &ColumnDefinition) -> ColumnAttributes {
    ColumnAttributes {
        collation: column.collation.clone(),
        not_null: column.not_null,
        value: match &column.default {
            ColumnDefault::None => ColumnValue::Unset,
            ColumnDefault::Expression(value) => ColumnValue::Default(value.clone()),
            ColumnDefault::Generated { expression, stored } => ColumnValue::Generated {
                expression: expression.clone(),
                stored: *stored,
            },
            ColumnDefault::Identity { .. } => ColumnValue::AutoIncrement,
        },
        comment: column.comment.clone(),
        check: column.check.clone(),
    }
}
