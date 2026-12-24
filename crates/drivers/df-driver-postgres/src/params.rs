use std::error::Error;

use bytes::BytesMut;
use df_driver_api::Param;
use tokio_postgres::types::{Format, IsNull, ToSql, Type, to_sql_checked};

/// A parameter value on its way to the server. Text is sent in text format, as `psql`
/// and libpq send it: the server parses it with the placeholder type's input function,
/// whatever that type is. Bytes are sent in binary format, and only as a `bytea`.
#[derive(Debug)]
pub(crate) struct PgParam<'a>(pub(crate) Option<&'a Param>);

impl ToSql for PgParam<'_> {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        match self.0 {
            Some(Param::Text(text)) => out.extend_from_slice(text.as_bytes()),
            // Another type would read the bytes as its own binary form.
            Some(Param::Bytes(_)) if *ty != Type::BYTEA => {
                return Err(format!("bytes cannot be bound to a {ty} placeholder").into());
            }
            Some(Param::Bytes(bytes)) => out.extend_from_slice(bytes),
            None => return Ok(IsNull::Yes),
        }
        Ok(IsNull::No)
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }

    fn encode_format(&self, _ty: &Type) -> Format {
        match self.0 {
            Some(Param::Bytes(_)) => Format::Binary,
            _ => Format::Text,
        }
    }

    to_sql_checked!();
}
