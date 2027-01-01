//! The statement of one change, as each engine writes it.

use df_sql::Dialect;
use df_sql::ddl::mysql::ColumnValue;
use df_sql::ddl::{self, mssql, mysql, sqlite};

use super::TableChange;
use super::columns::Redefined;
use crate::schema::create::index_statement;

/// `column` is the changed one as it then is, for the engines that define it anew.
pub(super) fn statement(
    dialect: Dialect,
    schema: &str,
    table: &str,
    change: &TableChange,
    column: Option<&Redefined>,
) -> String {
    match dialect {
        Dialect::Postgres => postgres(schema, table, change),
        Dialect::MySql => mysql(schema, table, change, column),
        Dialect::SqlServer => sql_server(schema, table, change, column),
        Dialect::Sqlite => sqlite(schema, table, change),
    }
}

fn postgres(schema: &str, table: &str, change: &TableChange) -> String {
    use TableChange::*;
    match change {
        RenameColumn { name, new_name } => ddl::rename_column(schema, table, name, new_name),
        AddColumn(column) => ddl::add_column(schema, table, column),
        RetypeColumn { name, data_type } => ddl::retype_column(schema, table, name, data_type),
        DropColumn { name } => ddl::drop_column(schema, table, name),
        SetNotNull { name } => ddl::set_not_null(schema, table, name),
        DropNotNull { name } => ddl::drop_not_null(schema, table, name),
        SetDefault { name, expression } => ddl::set_default(schema, table, name, expression),
        DropDefault { name } => ddl::drop_default(schema, table, name),
        AddIdentity { name, identity } => ddl::add_identity(schema, table, name, identity),
        AlterIdentity { name, from, to } => ddl::alter_identity(schema, table, name, from, to),
        DropIdentity { name } => ddl::drop_identity(schema, table, name),
        AddPrimaryKey(key) => ddl::add_primary_key(schema, table, key),
        AddUnique(key) => ddl::add_unique(schema, table, key),
        AddForeignKey(key) => ddl::add_foreign_key(schema, table, key),
        RenameKey { name, new_name } => ddl::rename_constraint(schema, table, name, new_name),
        AddCheck { expression } => ddl::add_check(schema, table, expression),
        DropPrimaryKey { name }
        | DropUnique { name }
        | DropForeignKey { name }
        | DropCheck { name } => ddl::drop_constraint(schema, table, name),
        DropIndex { name } => ddl::drop_index(schema, name),
        AddIndex(index) => index_statement(Dialect::Postgres, schema, table, index),
    }
}

fn mysql(schema: &str, table: &str, change: &TableChange, column: Option<&Redefined>) -> String {
    use TableChange::*;
    let redefine = |name: &str, column: &Redefined| {
        mysql::retype_column(schema, table, name, &column.data_type, &column.attributes)
    };
    match change {
        RenameColumn { name, new_name } => mysql::rename_column(schema, table, name, new_name),
        AddColumn(column) => mysql::add_column(schema, table, column),
        DropColumn { name } => mysql::drop_column(schema, table, name),
        AddPrimaryKey(key) => mysql::add_primary_key(schema, table, key),
        DropPrimaryKey { .. } => mysql::drop_primary_key(schema, table),
        AddUnique(key) => mysql::add_unique(schema, table, key),
        DropUnique { name } | DropIndex { name } => mysql::drop_index(schema, table, name),
        AddForeignKey(key) => mysql::add_foreign_key(schema, table, key),
        DropForeignKey { name } => mysql::drop_foreign_key(schema, table, name),
        RenameKey { name, new_name } => mysql::rename_index(schema, table, name, new_name),
        AddCheck { expression } => mysql::add_check(schema, table, expression),
        DropCheck { name } => column.map_or_else(
            || mysql::drop_constraint(schema, table, name),
            |column| redefine(name, column),
        ),
        AddIndex(index) => index_statement(Dialect::MySql, schema, table, index),
        RetypeColumn { name, .. }
        | SetNotNull { name }
        | DropNotNull { name }
        | SetDefault { name, .. }
        | DropDefault { name }
        | AddIdentity { name, .. }
        | DropIdentity { name } => {
            // `needs_definition` had the column read.
            column.map_or_else(String::new, |column| redefine(name, column))
        }
        // `accepted` refuses it.
        AlterIdentity { .. } => String::new(),
    }
}

fn sql_server(
    schema: &str,
    table: &str,
    change: &TableChange,
    column: Option<&Redefined>,
) -> String {
    use TableChange::*;
    match change {
        RenameColumn { name, new_name } => mssql::rename_column(schema, table, name, new_name),
        AddColumn(column) => mssql::add_column(schema, table, column),
        RetypeColumn { name, .. } | SetNotNull { name } | DropNotNull { name } => {
            // `needs_definition` had the column read.
            column.map_or_else(String::new, |column| {
                redefine_on_sql_server(schema, table, name, column)
            })
        }
        DropColumn { name } => mssql::drop_column(schema, table, name),
        SetDefault { name, expression } => mssql::add_default(schema, table, name, expression),
        DropDefault { name } => mssql::drop_default(schema, table, name),
        AddPrimaryKey(key) => mssql::add_primary_key(schema, table, key),
        AddUnique(key) => mssql::add_unique(schema, table, key),
        AddForeignKey(key) => mssql::add_foreign_key(schema, table, key),
        RenameKey { name, new_name } => mssql::rename_object(schema, name, new_name),
        AddCheck { expression } => mssql::add_check(schema, table, expression),
        DropPrimaryKey { name }
        | DropUnique { name }
        | DropForeignKey { name }
        | DropCheck { name } => mssql::drop_constraint(schema, table, name),
        DropIndex { name } => mssql::drop_index(schema, table, name),
        AddIndex(index) => index_statement(Dialect::SqlServer, schema, table, index),
        // `accepted` refuses them.
        AddIdentity { .. } | AlterIdentity { .. } | DropIdentity { .. } => String::new(),
    }
}

fn redefine_on_sql_server(schema: &str, table: &str, name: &str, column: &Redefined) -> String {
    let alter = mssql::retype_column(
        schema,
        table,
        name,
        &column.data_type,
        column.attributes.collation.as_deref(),
        column.attributes.not_null,
    );
    match &column.attributes.value {
        ColumnValue::Default(expression) => {
            mssql::retype_column_keeping_default(schema, table, name, expression, &alter)
        }
        _ => alter,
    }
}

/// `accepted` lets through only what `alter table` and indexes can do here.
fn sqlite(schema: &str, table: &str, change: &TableChange) -> String {
    use TableChange::*;
    match change {
        RenameColumn { name, new_name } => sqlite::rename_column(schema, table, name, new_name),
        AddColumn(column) => sqlite::add_column(schema, table, column),
        DropColumn { name } => sqlite::drop_column(schema, table, name),
        DropIndex { name } => sqlite::drop_index(schema, name),
        AddIndex(index) => index_statement(Dialect::Sqlite, schema, table, index),
        RetypeColumn { .. }
        | SetNotNull { .. }
        | DropNotNull { .. }
        | SetDefault { .. }
        | DropDefault { .. }
        | AddIdentity { .. }
        | AlterIdentity { .. }
        | DropIdentity { .. }
        | AddPrimaryKey(_)
        | DropPrimaryKey { .. }
        | AddUnique(_)
        | DropUnique { .. }
        | AddForeignKey(_)
        | DropForeignKey { .. }
        | RenameKey { .. }
        | AddCheck { .. }
        | DropCheck { .. } => String::new(),
    }
}
