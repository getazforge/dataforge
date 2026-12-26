//! What PostgreSQL is asked to run.

use df_sql::ddl;

use super::{DbObject, ObjectAction};

pub(super) fn statement(action: &ObjectAction) -> String {
    match action {
        ObjectAction::Drop {
            object,
            if_exists,
            cascade,
        } => {
            let (if_exists, cascade) = (*if_exists, *cascade);
            match object {
                DbObject::Schema { name } => ddl::drop_schema(name, if_exists, cascade),
                DbObject::Table { schema, name } => {
                    ddl::drop_table(schema, name, if_exists, cascade)
                }
                DbObject::View { schema, name } => ddl::drop_view(schema, name, if_exists, cascade),
                DbObject::MaterializedView { schema, name } => {
                    ddl::drop_materialized_view(schema, name, if_exists, cascade)
                }
                DbObject::Routine {
                    schema,
                    name,
                    kind,
                    arguments,
                } => ddl::drop_routine(*kind, schema, name, arguments, if_exists, cascade),
            }
        }
        ObjectAction::Truncate {
            schema,
            table,
            restart_identity,
        } => ddl::truncate_table(schema, table, *restart_identity),
        ObjectAction::Rename { object, new_name } => match object {
            DbObject::Schema { name } => ddl::rename_schema(name, new_name),
            DbObject::Table { schema, name } => ddl::rename_table(schema, name, new_name),
            DbObject::View { schema, name } => ddl::rename_view(schema, name, new_name),
            DbObject::MaterializedView { schema, name } => {
                ddl::rename_materialized_view(schema, name, new_name)
            }
            DbObject::Routine {
                schema,
                name,
                kind,
                arguments,
            } => ddl::rename_routine(*kind, schema, name, arguments, new_name),
        },
    }
}
