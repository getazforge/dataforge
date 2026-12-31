//! `create table` and its indexes.

use super::{literal, quote};
use crate::ddl::create::{Index, Partitioning, TableDesign, names, table_statement};
use crate::quote::qualified_with;

/// An index declared inside `create table`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableIndex {
    pub name: String,
    pub unique: bool,
    /// `btree`, `fulltext` or `spatial`, as the catalog names it.
    pub method: String,
    /// The indexed parts in parentheses and the options that follow them, as SQL.
    pub elements: String,
    pub comment: Option<String>,
}

pub fn create_table(design: &TableDesign) -> String {
    create_table_with_indexes(design, &[], None)
}

/// [`create_table`] with the table's indexes and comment, so one statement creates all
/// of it: an `auto_increment` column needs its index from the start, and a foreign key
/// makes an index of its own unless one is already there.
pub fn create_table_with_indexes(
    design: &TableDesign,
    indexes: &[TableIndex],
    comment: Option<&str>,
) -> String {
    let mut statement = table_statement(
        design,
        &Partitioning::default(),
        quote,
        |key| qualified_with(quote, &key.ref_schema, &key.ref_table),
        indexes.iter().map(index_element),
    );
    if let Some(comment) = comment {
        statement += &format!(" comment = {}", literal(comment));
    }
    statement
}

fn index_element(index: &TableIndex) -> String {
    let kind = match index.method.as_str() {
        "fulltext" => "fulltext ",
        "spatial" => "spatial ",
        _ if index.unique => "unique ",
        _ => "",
    };
    let mut element = format!("{kind}index {} {}", quote(&index.name), index.elements);
    if let Some(comment) = &index.comment {
        element += &format!(" comment {}", literal(comment));
    }
    element
}

/// The index a table design asks for. Its name is bare: it lives in its table.
pub fn create_design_index(schema: &str, table: &str, index: &Index) -> String {
    format!(
        "create {}index {} on {} ({})",
        if index.unique { "unique " } else { "" },
        quote(&index.name),
        qualified_with(quote, schema, table),
        names(&index.columns, quote)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddl::{Column, Constraint, ForeignKey, TableKey};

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
    fn creates_a_table_with_every_name_in_backticks() {
        let design = TableDesign {
            schema: "shop".to_owned(),
            table: "order".to_owned(),
            columns: vec![column("id", "int", true), column("a`b", "int", false)],
            primary_key: TableKey::unnamed(strings(&["id"])),
            foreign_keys: vec![ForeignKey {
                columns: strings(&["a`b"]),
                ref_schema: "other".to_owned(),
                ref_table: "key".to_owned(),
                ref_columns: strings(&["id"]),
                ..ForeignKey::default()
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
            "create table `shop`.`order` (\n    `id` int not null,\n    `a``b` int,\n    \
             primary key (`id`),\n    \
             foreign key (`a``b`) references `other`.`key` (`id`),\n    \
             check (id > 0),\n    constraint `rank` unique (id)\n)"
        );
    }

    #[test]
    fn indexes_the_qualified_table_under_a_bare_name() {
        let index = Index {
            name: "By Name".to_owned(),
            columns: strings(&["last", "first"]),
            unique: false,
        };
        assert_eq!(
            create_design_index("shop", "t", &index),
            "create index `By Name` on `shop`.`t` (`last`, `first`)"
        );
    }

    #[test]
    fn declares_indexes_and_the_comment_with_the_table() {
        let design = TableDesign {
            schema: "shop".to_owned(),
            table: "t".to_owned(),
            columns: vec![column("a", "int", false)],
            ..TableDesign::default()
        };
        let index = |name: &str, unique, method: &str, comment: Option<&str>| TableIndex {
            name: name.to_owned(),
            unique,
            method: method.to_owned(),
            elements: "(`a`)".to_owned(),
            comment: comment.map(str::to_owned),
        };
        let indexes = [
            index("u", true, "btree", None),
            index("k`", false, "btree", Some("it's")),
            index("f", false, "fulltext", None),
            index("s", false, "spatial", None),
        ];
        assert_eq!(
            create_table_with_indexes(&design, &indexes, Some(r"a \ b")),
            "create table `shop`.`t` (\n    `a` int,\n    unique index `u` (`a`),\n    \
             index `k``` (`a`) comment 'it''s',\n    fulltext index `f` (`a`),\n    \
             spatial index `s` (`a`)\n) comment = 'a \\\\ b'"
        );
    }
}
