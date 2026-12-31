//! The keys, defaults and indexes of an existing table.

use super::default::without_default;
use super::{alter_table, qualified, quote};
use crate::ddl::alter::{add_element_with, drop_constraint_with};
use crate::ddl::key::{
    ForeignKey, TableKey, foreign_key_element, primary_key_element, unique_element,
};

pub fn add_primary_key(schema: &str, table: &str, key: &TableKey) -> String {
    add_element_with(quote, schema, table, &primary_key_element(key, quote))
}

pub fn add_unique(schema: &str, table: &str, key: &TableKey) -> String {
    add_element_with(quote, schema, table, &unique_element(key, quote))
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
    use crate::ddl::ReferentialAction;

    #[test]
    fn writes_keys_and_indexes_in_brackets() {
        let key = TableKey::unnamed(vec!["a]b".to_owned()]);
        assert_eq!(
            add_primary_key("dbo", "t", &key),
            "alter table [dbo].[t] add primary key ([a]]b])"
        );
        let foreign = ForeignKey {
            name: "t f".to_owned(),
            columns: vec!["a".to_owned()],
            ref_schema: "s".to_owned(),
            ref_table: "p".to_owned(),
            ref_columns: vec!["id".to_owned()],
            on_delete: Some(ReferentialAction::Cascade),
            on_update: Some(ReferentialAction::NoAction),
        };
        assert_eq!(
            add_foreign_key("dbo", "t", &foreign),
            "alter table [dbo].[t] add constraint [t f] foreign key ([a]) \
             references [s].[p] ([id]) on delete cascade on update no action"
        );
        assert_eq!(drop_index("dbo", "t", "i"), "drop index [i] on [dbo].[t]");
        assert!(drop_default("dbo", "t", "n").ends_with("if @default is not null exec (@sql)"));
    }
}
