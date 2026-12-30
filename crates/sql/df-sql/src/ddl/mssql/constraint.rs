//! The keys, defaults and indexes of an existing table.

use super::default::without_default;
use super::{alter_table, qualified, quote};
use crate::ddl::alter::{add_element_with, drop_constraint_with};
use crate::ddl::create::{ForeignKey, foreign_key_element, primary_key_element, unique_element};

pub fn add_primary_key(schema: &str, table: &str, columns: &[String]) -> String {
    add_element_with(quote, schema, table, &primary_key_element(columns, quote))
}

pub fn add_unique(schema: &str, table: &str, columns: &[String]) -> String {
    add_element_with(quote, schema, table, &unique_element(columns, quote))
}

pub fn add_foreign_key(schema: &str, table: &str, key: &ForeignKey) -> String {
    let referenced = qualified(&key.ref_schema, &key.ref_table);
    let element = foreign_key_element(key, &referenced, quote);
    add_element_with(quote, schema, table, &element)
}

pub fn drop_constraint(schema: &str, table: &str, name: &str) -> String {
    drop_constraint_with(quote, schema, table, name)
}

/// The column's default, in place of the one it may have.
pub fn add_default(schema: &str, table: &str, name: &str, expression: &str) -> String {
    let add = format!(
        "{} add default {expression} for {}",
        alter_table(schema, table),
        quote(name)
    );
    without_default(schema, table, name, &add, None)
}

pub fn drop_default(schema: &str, table: &str, name: &str) -> String {
    without_default(schema, table, name, "", None)
        .trim_end()
        .to_owned()
}

pub fn drop_index(schema: &str, table: &str, name: &str) -> String {
    format!("drop index {} on {}", quote(name), qualified(schema, table))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_keys_and_indexes_in_brackets() {
        let columns = ["a]b".to_owned()];
        assert_eq!(
            add_primary_key("dbo", "t", &columns),
            "alter table [dbo].[t] add primary key ([a]]b])"
        );
        assert_eq!(drop_index("dbo", "t", "i"), "drop index [i] on [dbo].[t]");
        assert!(drop_default("dbo", "t", "n").ends_with("if @default is not null exec (@sql)"));
    }
}
