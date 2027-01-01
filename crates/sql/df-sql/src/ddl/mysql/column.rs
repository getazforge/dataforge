//! A MySQL column with all it has, as `create table` declares it and `modify column`
//! redefines it.

use super::quote;
use crate::ddl::Column;
use crate::quote::qualified_with;

/// What a column has besides its name and type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnAttributes {
    /// Set when it differs from the table's.
    pub collation: Option<String>,
    pub not_null: bool,
    pub value: ColumnValue,
    pub comment: Option<String>,
    /// The condition of the check inside the column, which only MariaDB keeps there.
    pub check: Option<String>,
}

/// Where a column's value comes from when a row does not give one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ColumnValue {
    #[default]
    Unset,
    /// What follows `default`, as SQL: it may carry an `on update` clause.
    Default(String),
    Generated {
        expression: String,
        stored: bool,
    },
    AutoIncrement,
}

/// `modify column` redefines the whole column, so what the column has is repeated:
/// MySQL drops whatever the statement leaves out.
pub fn retype_column(
    schema: &str,
    table: &str,
    name: &str,
    data_type: &str,
    attributes: &ColumnAttributes,
) -> String {
    format!(
        "alter table {} modify column {} {}",
        qualified_with(quote, schema, table),
        quote(name),
        declaration(data_type, attributes)
    )
}

/// A column as `create table` declares it.
pub fn column(name: &str, data_type: &str, attributes: &ColumnAttributes) -> Column {
    Column {
        name: name.to_owned(),
        data_type: declaration(data_type, attributes),
        // Written with the other clauses: MySQL takes it only after `generated`.
        not_null: false,
    }
}

/// `column` as the whole primary key, which an `auto_increment` one added to a table with
/// rows must be from the start: each row gets its number then.
pub fn primary_key_column(column: Column) -> Column {
    Column {
        data_type: column.data_type + " primary key",
        ..column
    }
}

/// The type and every clause that follows it, in the order MySQL takes them.
fn declaration(data_type: &str, attributes: &ColumnAttributes) -> String {
    // A generated column takes its reference system only after the other clauses.
    let (data_type, reference_system) = match (&attributes.value, data_type.split_once(" srid ")) {
        (ColumnValue::Generated { .. }, Some((data_type, srid))) => (data_type, Some(srid)),
        _ => (data_type, None),
    };
    let mut declaration = data_type.to_owned();
    if let Some(collation) = attributes.collation.as_deref()
        && takes_collation(data_type)
    {
        declaration += &format!(" collate {collation}");
    }
    if let ColumnValue::Generated { expression, stored } = &attributes.value {
        let kind = if *stored { "stored" } else { "virtual" };
        declaration += &format!(" generated always as ({expression}) {kind}");
    }
    if attributes.not_null {
        declaration += " not null";
    }
    match &attributes.value {
        ColumnValue::Default(value) => declaration += &format!(" default {value}"),
        ColumnValue::AutoIncrement => declaration += " auto_increment",
        ColumnValue::Unset | ColumnValue::Generated { .. } => {}
    }
    if let Some(comment) = &attributes.comment {
        declaration += &format!(" comment {}", literal(comment));
    }
    if let Some(srid) = reference_system {
        declaration += &format!(" srid {srid}");
    }
    if let Some(check) = &attributes.check {
        declaration += &format!(" check ({check})");
    }
    declaration
}

/// Whether the column's collation goes with `data_type`: a text type that does not name
/// its own. MySQL refuses a second `collate`, and a collation of another character set.
fn takes_collation(data_type: &str) -> bool {
    let data_type = data_type.trim().to_ascii_lowercase();
    let end = data_type
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(data_type.len());
    matches!(
        &data_type[..end],
        "char"
            | "character"
            | "varchar"
            | "nchar"
            | "nvarchar"
            | "national"
            | "tinytext"
            | "text"
            | "mediumtext"
            | "longtext"
            | "long"
            | "enum"
            | "set"
    ) && !["collate", "character set", "charset"]
        .iter()
        .any(|clause| data_type.contains(clause))
}

/// A string literal as MySQL reads it, where a backslash escapes.
pub fn literal(value: &str) -> String {
    crate::quote::literal(&value.replace('\\', "\\\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retyped(data_type: &str, attributes: ColumnAttributes) -> String {
        retype_column("shop", "t", "n", data_type, &attributes)
            .strip_prefix("alter table `shop`.`t` modify column `n` ")
            .expect("modifies the column")
            .to_owned()
    }

    fn valued(value: ColumnValue) -> ColumnAttributes {
        ColumnAttributes {
            value,
            ..ColumnAttributes::default()
        }
    }

    #[test]
    fn an_auto_increment_column_can_be_the_primary_key() {
        let attributes = ColumnAttributes {
            not_null: true,
            ..valued(ColumnValue::AutoIncrement)
        };
        assert_eq!(
            primary_key_column(column("id", "int", &attributes)).data_type,
            "int not null auto_increment primary key"
        );
    }

    #[test]
    fn retypes_a_plain_column_by_its_new_type_alone() {
        assert_eq!(retyped("bigint", ColumnAttributes::default()), "bigint");
    }

    #[test]
    fn repeats_each_attribute() {
        let collation = ColumnAttributes {
            collation: Some("utf8mb4_bin".to_owned()),
            ..ColumnAttributes::default()
        };
        let not_null = ColumnAttributes {
            not_null: true,
            ..ColumnAttributes::default()
        };
        let comment = ColumnAttributes {
            comment: Some(r"it's a \ path".to_owned()),
            ..ColumnAttributes::default()
        };
        let generated = |stored| {
            valued(ColumnValue::Generated {
                expression: "`a` + 1".to_owned(),
                stored,
            })
        };
        let cases = [
            (retyped("text", collation), "text collate utf8mb4_bin"),
            (retyped("bigint", not_null), "bigint not null"),
            (
                retyped("bigint", valued(ColumnValue::Default("'7'".to_owned()))),
                "bigint default '7'",
            ),
            (
                retyped("bigint", valued(ColumnValue::AutoIncrement)),
                "bigint auto_increment",
            ),
            (
                retyped("bigint", comment),
                r"bigint comment 'it''s a \\ path'",
            ),
            (
                retyped("bigint", generated(false)),
                "bigint generated always as (`a` + 1) virtual",
            ),
            (
                retyped("bigint", generated(true)),
                "bigint generated always as (`a` + 1) stored",
            ),
        ];
        for (statement, expected) in cases {
            assert_eq!(statement, expected);
        }
    }

    #[test]
    fn repeats_every_attribute_together_on_an_odd_name() {
        let mut attributes = ColumnAttributes {
            collation: Some("latin1_bin".to_owned()),
            not_null: true,
            value: ColumnValue::Default("'x'".to_owned()),
            comment: Some("c".to_owned()),
            check: Some("`a``; b` <> ''".to_owned()),
        };
        assert_eq!(
            retype_column("shop", "order", "a`; b", "varchar(30)", &attributes),
            "alter table `shop`.`order` modify column `a``; b` varchar(30) \
             collate latin1_bin not null default 'x' comment 'c' check (`a``; b` <> '')"
        );

        attributes.value = ColumnValue::Generated {
            expression: "upper(`b`)".to_owned(),
            stored: true,
        };
        assert_eq!(
            retyped("varchar(30)", attributes),
            "varchar(30) collate latin1_bin generated always as (upper(`b`)) stored \
             not null comment 'c' check (`a``; b` <> '')"
        );
    }

    #[test]
    fn leaves_the_collation_out_where_the_new_type_cannot_take_it() {
        let collated = ColumnAttributes {
            collation: Some("utf8mb4_bin".to_owned()),
            ..ColumnAttributes::default()
        };
        for data_type in [
            "int",
            "varbinary(8)",
            "json",
            "varchar(9) collate latin1_bin",
            "text CHARACTER SET latin1",
        ] {
            assert_eq!(retyped(data_type, collated.clone()), data_type);
        }
        for data_type in ["CHAR(3)", "enum('a')", "longtext"] {
            assert_eq!(
                retyped(data_type, collated.clone()),
                format!("{data_type} collate utf8mb4_bin")
            );
        }
    }
}
