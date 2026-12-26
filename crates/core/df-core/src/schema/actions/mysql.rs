//! What MySQL is asked to run.

use df_sql::ddl;

use super::{DbObject, ObjectAction};

/// `Err` is what MySQL lacks.
pub(super) fn statement(action: &ObjectAction) -> Result<String, &'static str> {
    Ok(match action {
        ObjectAction::Drop {
            object,
            if_exists,
            cascade,
        } => match object {
            DbObject::MaterializedView { .. } => return Err("drop materialized view"),
            // MySQL takes the word and ignores it.
            _ if *cascade => return Err("cascade"),
            DbObject::Schema { name } => ddl::mysql::drop_database(name, *if_exists),
            DbObject::Table { schema, name } => ddl::mysql::drop_table(schema, name, *if_exists),
            DbObject::View { schema, name } => ddl::mysql::drop_view(schema, name, *if_exists),
            DbObject::Routine {
                schema, name, kind, ..
            } => ddl::mysql::drop_routine(*kind, schema, name, *if_exists),
        },
        // `truncate` always restarts `auto_increment`, so keeping it cannot be done.
        ObjectAction::Truncate {
            restart_identity: false,
            ..
        } => return Err("keep identity"),
        ObjectAction::Truncate { schema, table, .. } => ddl::mysql::truncate_table(schema, table),
        ObjectAction::Rename { object, new_name } => match object {
            DbObject::Schema { .. } => return Err("rename database"),
            DbObject::MaterializedView { .. } => return Err("rename materialized view"),
            DbObject::Routine { .. } => return Err("rename routine"),
            DbObject::Table { schema, name } | DbObject::View { schema, name } => {
                ddl::mysql::rename_table(schema, name, new_name)
            }
        },
    })
}
