//! The migration script. Its order lets each statement find what it needs: indexes are
//! dropped first, columns change before the indexes and new tables that use them, and
//! tables and columns are dropped last.

use df_driver_api::{ColumnDefault, TableDefinition};
use df_sql::ddl;

use super::{Comparison, Difference};
use crate::generate::order::dependency_order;
use crate::generate::table::{self, Named};
use crate::schema::{ScriptConfirmation, create_statement};

impl Comparison {
    /// The statements that turn the target into the origin. Those that drop a table, a
    /// column or an index, and so a changed index as a whole, only with `destructive`.
    pub fn statements(&self, destructive: bool) -> Vec<String> {
        let schema = self.target.as_str();
        let mut drop_indexes = Vec::new();
        let mut add_columns = Vec::new();
        let mut drop_defaults = Vec::new();
        let mut retypes = Vec::new();
        let mut set_defaults = Vec::new();
        let mut nullability = Vec::new();
        let mut create_indexes = Vec::new();
        let mut missing = Vec::new();
        let mut extra = Vec::new();
        let mut drop_columns = Vec::new();
        for difference in &self.differences {
            match difference {
                Difference::MissingTable { table, definition } => missing.push(Named {
                    schema,
                    name: table,
                    definition: definition.clone(),
                }),
                Difference::ExtraTable { table, definition } => extra.push((table, definition)),
                Difference::MissingColumn { table, column } => {
                    add_columns.push(ddl::add_column(schema, table, &table::column(column)));
                }
                Difference::ExtraColumn { table, name } => {
                    drop_columns.push(ddl::drop_column(schema, table, name));
                }
                Difference::ColumnType { table, column } => {
                    let data_type = table::type_clause(column);
                    retypes.push(ddl::retype_column(schema, table, &column.name, &data_type));
                }
                // Dropped before and set after a type change, which an old default can
                // prevent.
                Difference::Default {
                    table,
                    name,
                    from,
                    to,
                } => match (from, to) {
                    (ColumnDefault::Expression(_), ColumnDefault::None) => {
                        drop_defaults.push(ddl::drop_default(schema, table, name));
                    }
                    (ColumnDefault::None, ColumnDefault::Expression(expression)) => {
                        set_defaults.push(ddl::set_default(schema, table, name, expression));
                    }
                    (ColumnDefault::Expression(_), ColumnDefault::Expression(expression)) => {
                        drop_defaults.push(ddl::drop_default(schema, table, name));
                        set_defaults.push(ddl::set_default(schema, table, name, expression));
                    }
                    _ => {}
                },
                Difference::Nullability {
                    table,
                    name,
                    not_null,
                } => nullability.push(if *not_null {
                    ddl::set_not_null(schema, table, name)
                } else {
                    ddl::drop_not_null(schema, table, name)
                }),
                Difference::MissingIndex { index, .. } => {
                    create_indexes.push(create_statement(index, schema, index.unique));
                }
                Difference::ExtraIndex { name, .. } => {
                    drop_indexes.push(ddl::drop_index(schema, name));
                }
                Difference::ChangedIndex { index, .. } => {
                    if destructive {
                        drop_indexes.push(ddl::drop_index(schema, &index.name));
                        create_indexes.push(create_statement(index, schema, index.unique));
                    }
                }
            }
        }
        if !destructive {
            drop_indexes.clear();
            drop_columns.clear();
            extra.clear();
        }
        [
            drop_indexes,
            add_columns,
            drop_defaults,
            retypes,
            set_defaults,
            nullability,
            create_indexes,
            table::statements(&missing, schema),
            drop_tables(schema, &extra),
            drop_columns,
        ]
        .concat()
    }

    /// The script to confirm before it is applied; `None` when there is nothing to run.
    pub fn confirmation(&self, destructive: bool) -> Option<ScriptConfirmation> {
        let statements = self.statements(destructive);
        (!statements.is_empty()).then(|| ScriptConfirmation::new(statements))
    }
}

/// A table goes before the tables its foreign keys point to.
fn drop_tables(schema: &str, tables: &[(&String, &TableDefinition)]) -> Vec<String> {
    let dependencies: Vec<Vec<usize>> = tables
        .iter()
        .map(|(_, definition)| {
            let references = definition.constraints.iter().filter_map(|c| {
                let (referenced_schema, referenced) = c.references.as_ref()?;
                (referenced_schema == schema).then_some(referenced)
            });
            references
                .filter_map(|name| tables.iter().position(|(table, _)| *table == name))
                .collect()
        })
        .collect();
    dependency_order(&dependencies)
        .into_iter()
        .rev()
        .map(|index| ddl::drop_table(schema, tables[index].0, false, false))
        .collect()
}
