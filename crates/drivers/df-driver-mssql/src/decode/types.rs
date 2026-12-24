//! A column's type as SQL Server names it.

use tiberius::{ColumnData, ColumnType};

/// `tiberius` gives no size for a column, so the nullable integer, float and datetime types
/// are told apart by the `first` row's value, NULL or not. A result without rows has
/// the widest of each family.
pub(super) fn type_name(column: ColumnType, first: Option<&ColumnData<'_>>) -> &'static str {
    use ColumnType::*;
    match (column, first) {
        (Intn, Some(ColumnData::U8(_))) | (Int1, _) => "tinyint",
        (Intn, Some(ColumnData::I16(_))) | (Int2, _) => "smallint",
        (Intn, Some(ColumnData::I64(_))) | (Int8, _) => "bigint",
        (Intn, _) | (Int4, _) => "int",
        (Floatn, Some(ColumnData::F32(_))) | (Float4, _) => "real",
        (Floatn, _) | (Float8, _) => "float",
        (Datetimen, Some(ColumnData::SmallDateTime(_))) | (Datetime4, _) => "smalldatetime",
        (Datetimen, _) | (Datetime, _) => "datetime",
        (Bit | Bitn, _) => "bit",
        (Money, _) => "money",
        (Money4, _) => "smallmoney",
        (Decimaln, _) => "decimal",
        (Numericn, _) => "numeric",
        (Guid, _) => "uniqueidentifier",
        (Daten, _) => "date",
        (Timen, _) => "time",
        (Datetime2, _) => "datetime2",
        (DatetimeOffsetn, _) => "datetimeoffset",
        (BigChar, _) => "char",
        (BigVarChar, _) => "varchar",
        (NChar, _) => "nchar",
        (NVarchar, _) => "nvarchar",
        (Text, _) => "text",
        (NText, _) => "ntext",
        (BigBinary, _) => "binary",
        (BigVarBin, _) => "varbinary",
        (Image, _) => "image",
        (Xml, _) => "xml",
        (Udt, _) => "udt",
        (SSVariant, _) => "sql_variant",
        (Null, _) => "null",
    }
}
