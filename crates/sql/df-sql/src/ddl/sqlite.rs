//! The statements SQLite writes differently. It qualifies the object being created, never
//! the table that object points at. Renaming, adding and dropping a column have
//! PostgreSQL's syntax (3.35 and later).

use super::create::{ForeignKey, Index, TableDesign, names, table_statement};
use crate::quote::{ident, qualified};

/// A foreign key stays within its table's schema, so the referenced table is bare. One
/// that names another schema keeps it: SQLite then refuses the script instead of
/// referencing a namesake.
pub fn create_table(design: &TableDesign) -> String {
    table_statement(design, |key| referenced_table(&design.schema, key))
}

/// The non-unique index a table design asks for.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    format!(
        "create index {} on {} ({})",
        qualified(schema, &index.name),
        ident(table),
        names(&index.columns)
    )
}

fn referenced_table(schema: &str, key: &ForeignKey) -> String {
    if key.ref_schema == schema {
        ident(&key.ref_table).into_owned()
    } else {
        qualified(&key.ref_schema, &key.ref_table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddl::Column;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    fn design(table: &str, columns: &[&str], references: (&str, &str)) -> TableDesign {
        TableDesign {
            schema: "main".to_owned(),
            table: table.to_owned(),
            columns: columns
                .iter()
                .map(|name| Column {
                    name: (*name).to_owned(),
                    data_type: "integer".to_owned(),
                    not_null: false,
                })
                .collect(),
            foreign_keys: vec![ForeignKey {
                columns: strings(columns),
                ref_schema: references.0.to_owned(),
                ref_table: references.1.to_owned(),
                ref_columns: strings(columns),
            }],
            ..TableDesign::default()
        }
    }

    #[test]
    fn references_a_table_by_its_bare_name() {
        let cases = [
            (
                design("child", &["a"], ("main", "parent")),
                "create table main.child (\n    a integer,\n    \
                 foreign key (a) references parent (a)\n)",
            ),
            (
                design("order", &["Id", "b"], ("main", "My Parent")),
                "create table main.\"order\" (\n    \"Id\" integer,\n    b integer,\n    \
                 foreign key (\"Id\", b) references \"My Parent\" (\"Id\", b)\n)",
            ),
            (
                design("child", &["a"], ("other", "parent")),
                "create table main.child (\n    a integer,\n    \
                 foreign key (a) references other.parent (a)\n)",
            ),
        ];
        for (design, expected) in cases {
            assert_eq!(create_table(&design), expected);
        }
    }

    #[test]
    fn qualifies_the_index_instead_of_its_table() {
        let cases = [
            (
                ("child", "child_a_idx", &["a"][..]),
                "create index main.child_a_idx on child (a)",
            ),
            (
                ("order", "By Name", &["last", "user"][..]),
                "create index main.\"By Name\" on \"order\" (last, \"user\")",
            ),
        ];
        for ((table, name, columns), expected) in cases {
            let index = Index {
                name: name.to_owned(),
                columns: strings(columns),
            };
            assert_eq!(create_design_index("main", table, &index), expected);
        }
    }
}
