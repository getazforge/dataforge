//! What SQLite is asked to run.

use df_sql::ddl;

use super::{DbObject, ObjectAction};

/// `Err` is what SQLite lacks.
pub(super) fn statement(action: &ObjectAction) -> Result<String, &'static str> {
    Ok(match action {
        ObjectAction::Drop {
            object,
            if_exists,
            cascade,
        } => match object {
            DbObject::Schema { .. } => return Err("drop schema"),
            DbObject::MaterializedView { .. } => return Err("drop materialized view"),
            DbObject::Routine { .. } => return Err("drop routine"),
            DbObject::Table { .. } | DbObject::View { .. } if *cascade => {
                return Err("cascade");
            }
            DbObject::Table { schema, name } => ddl::sqlite::drop_table(schema, name, *if_exists),
            DbObject::View { schema, name } => ddl::sqlite::drop_view(schema, name, *if_exists),
        },
        // Restarting it would take a second statement, on `sqlite_sequence`.
        ObjectAction::Truncate {
            restart_identity: true,
            ..
        } => return Err("restart identity"),
        ObjectAction::Truncate { schema, table, .. } => ddl::sqlite::truncate_table(schema, table),
        ObjectAction::Rename { object, new_name } => match object {
            DbObject::Schema { .. } => return Err("rename schema"),
            DbObject::View { .. } => return Err("rename view"),
            DbObject::MaterializedView { .. } => return Err("rename materialized view"),
            DbObject::Routine { .. } => return Err("rename routine"),
            DbObject::Table { schema, name } => ddl::sqlite::rename_table(schema, name, new_name),
        },
    })
}
