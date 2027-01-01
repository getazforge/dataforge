//! What SQL Server needs that the others do not: its errors carry no position, and a
//! value it cannot convert costs the whole transaction. So the columns' types are read,
//! and the values checked against them with `try_convert` before they are inserted.
//! What it converts but changes is in `takes`.

mod alias;
mod takes;

use df_driver_api::{ColumnDefault, DriverError, Engine, ExecOutcome, Session, TableDefinition};
use df_sql::quote::mssql_literal;

pub(super) use takes::Takes;

use super::infer::boolean;
use super::mapping::column_named;
use super::reader::Record;
use super::{ProposedColumn, Rejection};
use crate::CoreError;

/// The system types `try_convert` can check a text for. A value for any other type is
/// taken by every one (the character types), or left for the insert to refuse.
const CHECKED: &[&str] = &[
    "bigint",
    "bit",
    "date",
    "datetime",
    "datetime2",
    "datetimeoffset",
    "decimal",
    "float",
    "int",
    "money",
    "numeric",
    "real",
    "smalldatetime",
    "smallint",
    "smallmoney",
    "time",
    "tinyint",
    "uniqueidentifier",
];

/// The column each value of a record goes into, in the record's order; `None` for a name
/// the table does not have, which the insert refuses.
#[derive(Debug, Default)]
pub(super) struct TypedColumns(Vec<Option<Column>>);

#[derive(Clone, Debug)]
struct Column {
    name: String,
    type_name: String,
}

impl Column {
    fn named(&self) -> (&str, &str) {
        (&self.name, &self.type_name)
    }

    fn is_bit(&self) -> bool {
        self.type_name == "bit"
    }

    fn checked(&self) -> bool {
        let base = self.type_name.split('(').next().unwrap_or_default();
        CHECKED.contains(&base)
    }

    /// The T-SQL condition that `value` is not one of this column's.
    fn refuses(&self, value: &str) -> String {
        // `try_convert` makes a 1 of any number; only the two are meant.
        if self.is_bit() {
            format!("{value} not in (N'0', N'1')")
        } else {
            let type_name = &self.type_name;
            format!("({value} is not null and try_convert({type_name}, {value}) is null)")
        }
    }
}

impl TypedColumns {
    pub fn proposed(columns: &[ProposedColumn]) -> Self {
        let column = |c: &ProposedColumn| Column {
            name: c.name.clone(),
            type_name: c.sql_type.name(Engine::SqlServer).to_owned(),
        };
        Self(columns.iter().map(|c| Some(column(c))).collect())
    }

    /// Those of the table `schema.table`: the ones `names` asks for, or without names
    /// the ones an insert without a column list fills. An alias type is given as the
    /// system type it renames.
    pub async fn read(
        session: &mut dyn Session,
        schema: &str,
        table: &str,
        names: Option<&[String]>,
    ) -> Result<Self, CoreError> {
        let mut typed = match names {
            None => Self::in_table_order(session.table_definition(schema, table).await?),
            Some(names) => {
                let columns = session.describe_table(schema, table).await?.columns;
                let find = |name: &String| {
                    column_named(&columns, name).map(|c| Column {
                        name: c.name.clone(),
                        type_name: c.type_name.clone(),
                    })
                };
                Self(names.iter().map(find).collect())
            }
        };
        let bases = alias::base_types(session, schema, table).await?;
        for column in typed.0.iter_mut().flatten() {
            if let Some(base) = bases.get(&column.name) {
                column.type_name.clone_from(base);
            }
        }
        Ok(typed)
    }

    fn in_table_order(definition: Option<TableDefinition>) -> Self {
        let columns = definition.map(|d| d.columns).unwrap_or_default();
        let filled = columns.into_iter().filter(|c| {
            !matches!(
                c.default,
                ColumnDefault::Identity { .. } | ColumnDefault::Generated { .. }
            ) && c.type_name != "timestamp"
        });
        Self(
            filled
                .map(|c| {
                    Some(Column {
                        name: c.name,
                        type_name: c.type_name,
                    })
                })
                .collect(),
        )
    }

    /// `None` when the table was not found, or takes no value.
    pub fn names(&self) -> Option<Vec<String>> {
        let names: Vec<String> = self.0.iter().flatten().map(|c| c.name.clone()).collect();
        (!names.is_empty()).then_some(names)
    }

    /// The name and type of each value's column.
    pub fn types(&self) -> impl Iterator<Item = Option<(&str, &str)>> {
        self.0.iter().map(|c| c.as_ref().map(Column::named))
    }

    fn column(&self, col: usize) -> Option<&Column> {
        self.0.get(col)?.as_ref()
    }

    /// `records` as they are sent: `bit` takes `true` and `false` but not `t` and `f`,
    /// so all four go as `1` and `0`.
    pub fn values(&self, records: &[Record]) -> Vec<Record> {
        let mut values = records.to_vec();
        for record in &mut values {
            for (col, field) in record.fields.iter_mut().enumerate() {
                if !self.column(col).is_some_and(Column::is_bit) {
                    continue;
                }
                if let Some(truth) = field.as_deref().and_then(boolean) {
                    *field = Some(u8::from(truth).to_string());
                }
            }
        }
        values
    }

    /// The records holding a value the server cannot convert, each with the first such
    /// column, in one query.
    pub async fn unconvertible(
        &self,
        session: &mut dyn Session,
        records: &[Record],
    ) -> Result<Vec<(usize, usize)>, CoreError> {
        let Some(sql) = self.check(records) else {
            return Ok(Vec::new());
        };
        let ExecOutcome::Rows(set) = session.execute(&sql, records.len()).await? else {
            return Err(unexpected_answer());
        };
        set.rows
            .iter()
            .map(|row| {
                let number = |ix: usize| row.get(ix)?.as_deref()?.parse().ok();
                number(0).zip(number(1)).ok_or_else(unexpected_answer)
            })
            .collect()
    }

    /// `None` when no column or record needs checking.
    fn check(&self, records: &[Record]) -> Option<String> {
        let checked: Vec<(usize, &Column)> = (0..self.0.len())
            .filter_map(|col| Some((col, self.column(col)?)))
            .filter(|(_, column)| column.checked())
            .collect();
        // A record of another width is the insert's to refuse.
        let rows: Vec<String> = records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.fields.len() == self.0.len())
            .map(|(row, record)| {
                let values = checked.iter().map(|&(col, _)| match &record.fields[col] {
                    Some(text) => mssql_literal(text),
                    // Typed, or a column of NULLs alone would be taken for `int`.
                    None => "cast(null as nvarchar(max))".to_owned(),
                });
                format!("({row}, {})", values.collect::<Vec<_>>().join(", "))
            })
            .collect();
        if checked.is_empty() || rows.is_empty() {
            return None;
        }
        let names: Vec<String> = checked.iter().map(|(col, _)| format!("c{col}")).collect();
        let refusals: Vec<(usize, String)> = checked
            .iter()
            .zip(&names)
            .map(|(&(col, column), name)| (col, column.refuses(name)))
            .collect();
        let first: Vec<String> = refusals
            .iter()
            .map(|(col, refusal)| format!("when {refusal} then {col}"))
            .collect();
        let any: Vec<&str> = refusals.iter().map(|(_, r)| r.as_str()).collect();
        Some(format!(
            "select r, case {} end from (values {}) v(r, {}) where {} order by r",
            first.join(" "),
            rows.join(", "),
            names.join(", "),
            any.join(" or ")
        ))
    }

    /// The report for `record`, whose value in column `col` does not convert.
    pub fn rejection(&self, record: &Record, col: usize) -> Rejection {
        // Only a known column is checked.
        let (name, type_name) = self
            .column(col)
            .map_or(("", "value"), |c| (&c.name, &c.type_name));
        Rejection::of_value(record, col, name, type_name)
    }
}

/// The column a server message blames, of those the values go into: NULL not allowed
/// (515), too long (2628) and check constraints (547). A foreign key's message names the
/// referenced table's column, not this one's.
pub(super) fn blamed_column(error: &DriverError, columns: &TypedColumns) -> Option<usize> {
    let names_the_column = match error.code.as_deref() {
        Some("515" | "2628") => true,
        Some("547") => error.message.contains("CHECK constraint"),
        _ => false,
    };
    if !names_the_column {
        return None;
    }
    (0..columns.0.len()).find(|&col| {
        columns
            .column(col)
            .is_some_and(|c| error.message.contains(&format!("column '{}'", c.name)))
    })
}

fn unexpected_answer() -> CoreError {
    CoreError::UnexpectedResult("the check of the values to import".to_owned())
}

#[cfg(test)]
mod tests {
    use df_driver_api::ErrorKind;

    use super::*;

    fn columns(types: &[&str]) -> TypedColumns {
        let column = |(ix, type_name): (usize, &&str)| {
            Some(Column {
                name: format!("k{ix}"),
                type_name: (*type_name).to_owned(),
            })
        };
        TypedColumns(types.iter().enumerate().map(column).collect())
    }

    fn record(fields: &[Option<&str>]) -> Record {
        Record {
            line: 2,
            fields: fields.iter().map(|f| f.map(str::to_owned)).collect(),
        }
    }

    #[test]
    fn checks_only_the_types_a_text_may_not_fit() {
        let typed = columns(&["nvarchar(max)", "decimal(5,2)", "bit"]);
        let records = [
            record(&[Some("a"), None, Some("T")]),
            record(&[Some("short")]),
        ];
        let values = typed.values(&records);
        assert_eq!(values[0].fields[2].as_deref(), Some("1"));
        let refuses_number = "(c1 is not null and try_convert(decimal(5,2), c1) is null)";
        assert_eq!(
            typed.check(&values),
            Some(format!(
                "select r, case when {refuses_number} then 1 when c2 not in (N'0', N'1') then 2 \
                 end from (values (0, cast(null as nvarchar(max)), N'1')) v(r, c1, c2) \
                 where {refuses_number} or c2 not in (N'0', N'1') order by r"
            ))
        );
        assert_eq!(columns(&["nvarchar(20)"]).check(&records), None);
    }

    #[test]
    fn takes_the_column_only_from_messages_about_this_table() {
        let typed = columns(&["int", "int"]);
        let blamed = |code: &str, message: &str| {
            let error = DriverError {
                code: Some(code.to_owned()),
                ..DriverError::new(ErrorKind::Server, message)
            };
            blamed_column(&error, &typed)
        };
        assert_eq!(blamed("515", "into column 'k1', table 't'"), Some(1));
        assert_eq!(
            blamed("547", "CHECK constraint \"c\". column 'k0'."),
            Some(0)
        );
        assert_eq!(blamed("547", "FOREIGN KEY constraint. column 'k0'."), None);
        assert_eq!(blamed("2627", "key in column 'k0'"), None);
    }
}
