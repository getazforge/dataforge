//! A column of an alias type (`create type price from decimal(5,2)`) shows only the
//! type's name, so its base type is read from the catalog.

use std::collections::HashMap;

use df_driver_api::{ExecOutcome, Param, Session};
use df_driver_mssql::system_type;
use df_sql::quote::mssql_ident;

use super::unexpected_answer;
use crate::CoreError;

/// The columns whose type only renames a system type, `sysname` among them, with the
/// size the column has. A CLR type has no system type to take its place.
const ALIASED: &str = "select c.name, type_name(c.system_type_id), c.max_length, c.precision, \
       c.scale \
     from sys.columns c \
     join sys.types t on t.user_type_id = c.user_type_id \
     where c.object_id = object_id(?) and c.user_type_id <> c.system_type_id \
       and t.is_assembly_type = 0";

/// The system type of each such column of `schema.table`, by the column's name.
pub(super) async fn base_types(
    session: &mut dyn Session,
    schema: &str,
    table: &str,
) -> Result<HashMap<String, String>, CoreError> {
    let object = format!("{}.{}", mssql_ident(schema), mssql_ident(table));
    let params = [Some(Param::Text(object))];
    let answer = session
        .execute_with_params(ALIASED, &params, usize::MAX)
        .await?;
    let ExecOutcome::Rows(set) = answer else {
        return Err(unexpected_answer());
    };
    let column = |row: &Vec<Option<String>>| match row.as_slice() {
        [
            Some(name),
            Some(base),
            Some(length),
            Some(precision),
            Some(scale),
        ] => Ok((name.clone(), system_type(base, length, precision, scale))),
        _ => Err(unexpected_answer()),
    };
    set.rows.iter().map(column).collect()
}
