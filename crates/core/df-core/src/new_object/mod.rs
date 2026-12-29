//! The scripts to start a new object from. Each is valid as it is written, for the user
//! to change before running it; nothing here reaches a server.

#[cfg(test)]
mod tests;

use df_driver_api::Engine;
use df_sql::quote;

/// Stands for the table while none is chosen.
const ANY_TABLE: &str = "table_name";

/// A kind of object that can be created.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewObject {
    Table,
    View,
    MaterializedView,
    Column,
    PrimaryKey,
    ForeignKey,
    Index,
    Check,
    Sequence,
    Function,
    Procedure,
    Trigger,
    Schema,
    Database,
    User,
    Role,
}

impl NewObject {
    /// In the order they are offered.
    pub const ALL: [Self; 16] = [
        Self::Table,
        Self::View,
        Self::MaterializedView,
        Self::Column,
        Self::PrimaryKey,
        Self::ForeignKey,
        Self::Index,
        Self::Check,
        Self::Sequence,
        Self::Function,
        Self::Procedure,
        Self::Trigger,
        Self::Schema,
        Self::Database,
        Self::User,
        Self::Role,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Table => "Table",
            Self::View => "View",
            Self::MaterializedView => "Materialized view",
            Self::Column => "Column",
            Self::PrimaryKey => "Primary key",
            Self::ForeignKey => "Foreign key",
            Self::Index => "Index",
            Self::Check => "Check",
            Self::Sequence => "Sequence",
            Self::Function => "Function",
            Self::Procedure => "Procedure",
            Self::Trigger => "Trigger",
            Self::Schema => "Schema",
            Self::Database => "Database",
            Self::User => "User",
            Self::Role => "Role",
        }
    }

    /// Whether it is added to a table that exists.
    pub fn is_in_table(self) -> bool {
        matches!(
            self,
            Self::Column
                | Self::PrimaryKey
                | Self::ForeignKey
                | Self::Index
                | Self::Check
                | Self::Trigger
        )
    }

    /// The script that creates one in `schema`, on `table` for what a table holds. `None`
    /// where the engine lacks the kind or, as SQLite with keys and checks, cannot add it
    /// to a table that exists. Keys and indexes are on a column `id`.
    pub fn template(
        self,
        engine: Engine,
        schema: Option<&str>,
        table: Option<&str>,
    ) -> Option<String> {
        let names = Names {
            quote: quoting(engine)?,
            schema,
            table,
        };
        let on = names.table();
        Some(match self {
            Self::Table => new_table(engine, &names.created("new_table")),
            Self::View => format!(
                "create view {} as\n{};",
                names.created("new_view"),
                names.rows()
            ),
            Self::MaterializedView if engine == Engine::Postgres => format!(
                "create materialized view {} as\n{};",
                names.created("new_view"),
                names.rows()
            ),
            Self::Column => match engine {
                Engine::SqlServer => format!("alter table {on} add new_column nvarchar(100);"),
                _ => format!("alter table {on} add column new_column varchar(100);"),
            },
            Self::Index if engine == Engine::Sqlite => format!(
                "create index {} on {} (id);",
                names.created("new_index"),
                names.bare_table()
            ),
            Self::Index => format!("create index new_index on {on} (id);"),
            Self::Trigger => new_trigger(engine, &names),
            // All SQLite has is above.
            _ if engine == Engine::Sqlite => return None,
            Self::PrimaryKey => {
                format!("alter table {on}\n    add constraint new_pkey primary key (id);")
            }
            Self::ForeignKey => format!(
                "alter table {on}\n    add constraint new_fkey foreign key (id) references {on} (id);"
            ),
            // MySQL takes no auto-increment column here, so no column is guessed.
            Self::Check => format!("alter table {on}\n    add constraint new_check check (1 = 1);"),
            Self::Sequence if engine != Engine::MySql => format!(
                "create sequence {} start with 1 increment by 1;",
                names.created("new_sequence")
            ),
            Self::Function => new_function(engine, &names.created("new_function")),
            Self::Procedure => new_procedure(engine, &names.created("new_procedure")),
            // MySQL's schemas are its databases.
            Self::Schema if matches!(engine, Engine::Postgres | Engine::SqlServer) => {
                "create schema new_schema;".to_owned()
            }
            Self::Database => "create database new_database;".to_owned(),
            Self::User => new_user(engine).to_owned(),
            Self::Role => "create role new_role;".to_owned(),
            Self::MaterializedView | Self::Sequence | Self::Schema => return None,
        })
    }
}

/// The names a template writes, in its engine's quotes. The names it makes up need none.
struct Names<'a> {
    quote: fn(&str) -> String,
    schema: Option<&'a str>,
    table: Option<&'a str>,
}

impl Names<'_> {
    /// `name`, which is already written as it has to be, in the schema.
    fn created(&self, name: &str) -> String {
        match self.schema {
            Some(schema) => format!("{}.{name}", (self.quote)(schema)),
            None => name.to_owned(),
        }
    }

    fn bare_table(&self) -> String {
        (self.quote)(self.table.unwrap_or(ANY_TABLE))
    }

    fn table(&self) -> String {
        self.created(&self.bare_table())
    }

    /// The query of a view: the table's rows, or one that needs no table.
    fn rows(&self) -> String {
        match self.table {
            Some(_) => format!("select *\nfrom {}", self.table()),
            None => "select 1 as id".to_owned(),
        }
    }
}

/// How the engine quotes a name; `None` for one without SQL.
fn quoting(engine: Engine) -> Option<fn(&str) -> String> {
    match engine {
        Engine::Postgres => Some(|name| quote::ident(name).into_owned()),
        Engine::MySql | Engine::MariaDb => Some(quote::mysql_ident),
        Engine::SqlServer => Some(quote::mssql_ident),
        // SQLite reserves words PostgreSQL doesn't.
        Engine::Sqlite => Some(quote::quoted_ident),
        Engine::MongoDb | Engine::Redis => None,
    }
}

fn new_table(engine: Engine, name: &str) -> String {
    let (id, text) = match engine {
        Engine::MySql | Engine::MariaDb => ("bigint auto_increment", "varchar(100)"),
        Engine::SqlServer => ("bigint identity", "nvarchar(100)"),
        // Only this type makes SQLite number the rows.
        Engine::Sqlite => ("integer", "text"),
        _ => ("bigint generated always as identity", "text"),
    };
    format!("create table {name} (\n    id {id} primary key,\n    name {text} not null\n);")
}

fn new_function(engine: Engine, name: &str) -> String {
    match engine {
        Engine::MySql | Engine::MariaDb => format!(
            "create function {name}(amount int) returns int\n\
             deterministic\n\
             begin\n    return amount + 1;\nend;"
        ),
        Engine::SqlServer => format!(
            "create function {name}(@amount int) returns int\n\
             as\nbegin\n    return @amount + 1;\nend;"
        ),
        _ => format!(
            "create function {name}(amount integer) returns integer\n\
             language plpgsql\n\
             as $$\nbegin\n    return amount + 1;\nend;\n$$;"
        ),
    }
}

fn new_procedure(engine: Engine, name: &str) -> String {
    match engine {
        Engine::MySql | Engine::MariaDb => {
            format!("create procedure {name}()\nbegin\n    select 1;\nend;")
        }
        Engine::SqlServer => format!("create procedure {name}\nas\nbegin\n    select 1;\nend;"),
        _ => format!(
            "create procedure {name}()\nlanguage plpgsql\nas $$\nbegin\n    null;\nend;\n$$;"
        ),
    }
}

/// A trigger that changes nothing yet.
fn new_trigger(engine: Engine, names: &Names) -> String {
    let (name, on) = (names.created("new_trigger"), names.table());
    match engine {
        Engine::MySql | Engine::MariaDb => format!(
            "create trigger {name}\nbefore insert on {on}\nfor each row\n\
             begin\n    set @new_trigger = 1;\nend;"
        ),
        Engine::SqlServer => format!(
            "create trigger {name} on {on}\nafter insert\nas\n\
             begin\n    set nocount on;\nend;"
        ),
        Engine::Sqlite => format!(
            "create trigger {name}\nafter insert on {}\nbegin\n    select 1;\nend;",
            names.bare_table()
        ),
        // The trigger takes its table's schema; what it calls is a function of its own.
        _ => format!(
            "create function {name}() returns trigger\n\
             language plpgsql\n\
             as $$\nbegin\n    return new;\nend;\n$$;\n\n\
             create trigger new_trigger\nbefore insert on {on}\n\
             for each row execute function {name}();"
        ),
    }
}

/// A user nobody can sign in as until it is given a password.
fn new_user(engine: Engine) -> &'static str {
    match engine {
        Engine::MySql | Engine::MariaDb => "create user new_user account lock;",
        Engine::SqlServer => "create user new_user without login;",
        _ => "create user new_user;",
    }
}
