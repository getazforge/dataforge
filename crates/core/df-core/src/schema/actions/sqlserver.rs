//! What SQL Server is asked to run.

use df_sql::ddl;

use super::{DbObject, ObjectAction};

/// `Err` is what SQL Server lacks.
pub(super) fn statement(action: &ObjectAction) -> Result<String, &'static str> {
    Ok(match action {
        ObjectAction::Drop {
            object,
            if_exists,
            cascade,
        } => match object {
            DbObject::MaterializedView { .. } => return Err("drop materialized view"),
            _ if *cascade => return Err("cascade"),
            DbObject::Schema { name } => ddl::mssql::drop_schema(name, *if_exists),
            DbObject::Table { schema, name } => ddl::mssql::drop_table(schema, name, *if_exists),
            DbObject::View { schema, name } => ddl::mssql::drop_view(schema, name, *if_exists),
            DbObject::Routine {
                schema, name, kind, ..
            } => ddl::mssql::drop_routine(*kind, schema, name, *if_exists),
        },
        // `truncate` always reseeds the identity, so keeping it cannot be done.
        ObjectAction::Truncate {
            restart_identity: false,
            ..
        } => return Err("keep identity"),
        ObjectAction::Truncate { schema, table, .. } => ddl::mssql::truncate_table(schema, table),
        ObjectAction::Rename { object, new_name } => match object {
            DbObject::Schema { .. } => return Err("rename schema"),
            DbObject::MaterializedView { .. } => return Err("rename materialized view"),
            DbObject::Routine { .. } => return Err("rename routine"),
            DbObject::Table { schema, name } | DbObject::View { schema, name } => {
                ddl::mssql::rename_object(schema, name, new_name)
            }
        },
    })
}
