//! `create table` and its indexes.

use super::quote;
use crate::ddl::create::{Index, Partitioning, TableDesign, names, table_statement};
use crate::quote::qualified_with;

/// A column without `not null` is left to take nulls, as it does in the ODBC-style
/// sessions of the driver.
pub fn create_table(design: &TableDesign) -> String {
    table_statement(
        design,
        &Partitioning::default(),
        quote,
        |key| qualified_with(quote, &key.ref_schema, &key.ref_table),
        [],
    )
}

/// The non-unique index a table design asks for. Its name is bare: it lives in its table.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    format!(
        "create index {} on {} ({})",
        quote(&index.name),
        qualified_with(quote, schema, table),
        names(&index.columns, quote)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddl::{Column, Constraint, ForeignKey};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn column(name: &str, data_type: &str, not_null: bool) -> Column {
        Column {
            name: name.to_owned(),
            data_type: data_type.to_owned(),
            not_null,
        }
    }

    #[test]
    fn creates_a_table_with_every_name_in_brackets() {
        let design = TableDesign {
            schema: "dbo".to_owned(),
            table: "order".to_owned(),
            columns: vec![column("id", "int", true), column("a]b", "int", false)],
            primary_key: strings(&["id"]),
            foreign_keys: vec![ForeignKey {
                columns: strings(&["a]b"]),
                ref_schema: "other".to_owned(),
                ref_table: "key".to_owned(),
                ref_columns: strings(&["id"]),
            }],
            checks: strings(&["id > 0"]),
            constraints: vec![Constraint {
                name: "rank".to_owned(),
                definition: "unique (id)".to_owned(),
            }],
            ..TableDesign::default()
        };
        assert_eq!(
            create_table(&design),
            "create table [dbo].[order] (\n    [id] int not null,\n    [a]]b] int,\n    \
             primary key ([id]),\n    \
             foreign key ([a]]b]) references [other].[key] ([id]),\n    \
             check (id > 0),\n    constraint [rank] unique (id)\n)"
        );
    }

    #[test]
    fn indexes_the_qualified_table_under_a_bare_name() {
        let index = Index {
            name: "By Name".to_owned(),
            columns: strings(&["last", "first"]),
        };
        assert_eq!(
            create_design_index("dbo", "t", &index),
            "create index [By Name] on [dbo].[t] ([last], [first])"
        );
    }
}
