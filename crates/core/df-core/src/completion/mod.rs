//! What the editor offers at the caret (DG-EDT-004): the columns of the query's tables
//! where one is expected, those of one after its alias or its name and a dot, the tables and
//! views of a schema after its name and a dot, the tables to join after `join`, the tables to
//! read after `from` or to write, the columns `insert into t (` lists, and the routines an
//! expression or a call can name. MongoDB's expressions have their own.

mod columns;
mod documents;
mod from;
mod join;
mod resolve;
mod routines;
mod schema;

use df_driver_api::{Engine, RoutineKind};
use df_sql::references::{
    TableReference, WriteSite, call_site, column_site, expression_site, from_site,
    insert_columns_site, join_site, qualifier_at, table_references_as, write_site,
};
use df_sql::{Dialect, statement_at_as};

pub(crate) use self::resolve::named;
use self::resolve::{CurrentSchema, alias, is_alias_or_table, listed_schema, schema_of};
use crate::schema::dialect_of;
use crate::{CoreError, Explorer};
pub use df_driver_mongodb::database;
pub use documents::complete_documents;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    pub kind: SuggestionKind,
    /// The text that accepting the suggestion puts at the caret.
    pub insert: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Column {
        type_name: String,
    },
    /// A table with its alias and the `on` condition of a foreign key.
    Join,
    Table,
    View,
    MaterializedView,
    Function,
    Procedure,
    /// A MongoDB collection or view.
    Collection,
    /// A method of the MongoDB shell.
    Method,
}

/// The suggestions for a caret at byte `caret` of `text`. In a select list, `where`, `group
/// by`, `having`, `order by` and `on`, the columns of the tables of the caret's query, a
/// name that more than one has inserted with its table's. After `join`, the tables that a
/// foreign key connects to the query, then the other tables of its schemas and of
/// `current_schema`. After `from`, the tables of every schema, and after `insert into`,
/// `update`, `delete from` and `merge into` the views too; `truncate` takes only tables.
/// In all of them, those of `current_schema`, the tab's, come first. In the parentheses of
/// `insert into t`, the columns of `t`. Where an expression can start, the functions of
/// every schema follow the columns, and after `call` or `exec` the procedures are offered.
/// After a dot, the columns in table order when the word before it is an alias or a table
/// of the statement, else the tables, views and materialized views of the schema it names,
/// with its routines where one can be called, or none. A table written without its schema
/// is that of `current_schema`, and on MySQL, MariaDB and SQLite a table offered from it needs
/// no schema. Names are read and written by the rules of `engine`, quoted only when they
/// have to be, and one that is not SQL has no suggestions here. All come from the
/// explorer's cache, which loads on first use.
pub async fn complete(
    engine: Engine,
    text: &str,
    caret: usize,
    current_schema: Option<&str>,
    explorer: &mut Explorer,
) -> Result<Vec<Suggestion>, CoreError> {
    let Ok(dialect) = dialect_of(engine) else {
        return Ok(Vec::new());
    };
    let statement = statement_at_as(dialect, text, caret).map_or("", |s| s.text);
    // As the catalog spells it: a profile can name its database in another case.
    let listed = match current_schema {
        Some(written) => Some(listed_schema(dialect, written.to_owned(), explorer).await?),
        None => None,
    };
    let current_schema = listed.as_deref();
    if let Some(site) = join_site(dialect, text, caret) {
        return join::suggest(dialect, site, statement, current_schema, explorer).await;
    }
    let written = write_site(dialect, text, caret);
    if written.is_some() || from_site(dialect, text, caret) {
        let views = written == Some(WriteSite::Rows);
        return from::suggest(dialect, views, statement, current_schema, explorer).await;
    }
    if let Some(table) = insert_columns_site(dialect, text, caret) {
        let tables = std::slice::from_ref(&table);
        return columns::in_tables(dialect, tables, statement, current_schema, explorer).await;
    }
    let Some(word) = qualifier_at(dialect, text, caret) else {
        let routine = routine_site(dialect, text, caret);
        let mut offered = match column_site(dialect, text, caret) {
            Some(tables) => {
                columns::in_tables(dialect, &tables, statement, current_schema, explorer).await?
            }
            None => Vec::new(),
        };
        if let Some(kind) = routine {
            let routines =
                routines::suggest(dialect, kind, statement, current_schema, explorer).await?;
            offered.extend(routines);
        }
        return Ok(offered);
    };
    let references = table_references_as(dialect, statement);
    if !is_alias_or_table(dialect, &references, &word.name) {
        let routine = routine_site(dialect, text, word.span.start);
        return schema::suggest(dialect, &word.name, routine, explorer).await;
    }
    let current =
        columns::current_tables(dialect, &references, statement, current_schema, explorer).await?;
    let Some((schema, table)) =
        table_before_dot(dialect, &references, &word.name, current.as_ref())
    else {
        return Ok(Vec::new());
    };
    columns::of_table(dialect, schema, &table, explorer).await
}

/// The kind of routine that can be named at `caret`.
fn routine_site(dialect: Dialect, sql: &str, caret: usize) -> Option<RoutineKind> {
    if call_site(dialect, sql, caret) {
        return Some(RoutineKind::Procedure);
    }
    expression_site(dialect, sql, caret).then_some(RoutineKind::Function)
}

/// A sort key: `false`, which sorts first, for a table of the current schema.
fn outside(schema: &str, current_schema: Option<&str>) -> bool {
    current_schema != Some(schema)
}

/// The `(schema, table)` that `word`, before the dot, stands for among the `references` of
/// the caret's statement: an alias first, then a table's own name.
fn table_before_dot(
    dialect: Dialect,
    references: &[TableReference],
    word: &str,
    current: Option<&CurrentSchema<'_>>,
) -> Option<(String, String)> {
    let reference = named(dialect, references, alias, word).or_else(|| {
        named(
            dialect,
            references,
            |r| schema_of(r, current).map(|_| r.table.name.as_str()),
            word,
        )
    })?;
    let schema = schema_of(reference, current)?;
    Some((schema.to_owned(), reference.table.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table, as `schema.table`, of the word before the caret, which `|` marks.
    fn table_at(dialect: Dialect, marked: &str, tables: Option<&[&str]>) -> Option<String> {
        let caret = marked.find('|').expect("every case marks its caret");
        let text = marked.replacen('|', "", 1);
        let statement = statement_at_as(dialect, &text, caret)?.text;
        let current = tables.map(|tables| {
            let tables = tables.iter().map(|&name| name.to_owned());
            CurrentSchema::new(dialect, "sales", tables, statement)
        });
        let word = qualifier_at(dialect, &text, caret)?.name;
        let references = table_references_as(dialect, statement);
        table_before_dot(dialect, &references, &word, current.as_ref())
            .map(|(schema, table)| format!("{schema}.{table}"))
    }

    #[test]
    fn resolves_the_word_before_the_dot_to_a_table_of_the_statement() {
        let categories = Some("catalog.categories");
        // `|` marks the caret.
        let cases = [
            ("select c.| from catalog.categories c", categories),
            (
                "select * from catalog.categories as c where c.|",
                categories,
            ),
            ("select categories.| from catalog.categories", categories),
            ("select categories.| from catalog.categories c", categories),
            (
                "select catalog.categories.| from catalog.categories",
                categories,
            ),
            (
                "select \"C\".| from \"Sales\".\"Order Lines\" \"C\"",
                Some("Sales.Order Lines"),
            ),
            (
                "select C.| from CATALOG.Categories c",
                Some("catalog.categories"),
            ),
            // An alias wins over another table's name.
            ("select b.| from s.b join s.a b on true", Some("s.a")),
            // Only the caret's statement counts.
            (
                "select * from s.a x; select x.| from s.b x; select * from s.c x",
                Some("s.b"),
            ),
            ("select * from s.a x; select x.|", None),
            ("select x.|; select * from s.a x", None),
            // Nothing to resolve to.
            ("select z.| from catalog.categories c", None),
            ("select \"c\".| from catalog.categories \"C\"", None),
            ("select categories.| from categories", None),
            ("select c.| from categories c", None),
            ("select c| from catalog.categories c", None),
            ("select c.id| from catalog.categories c", None),
        ];
        for (marked, expected) in cases {
            let table = table_at(Dialect::Postgres, marked, None);
            assert_eq!(table.as_deref(), expected, "{marked}");
        }
    }

    #[test]
    fn resolves_a_table_written_without_its_schema_to_the_current_one() {
        let orders = Some("sales.orders");
        // The current schema has `orders`, `Order Lines` and `totals`. `|` marks the caret.
        let cases = [
            ("select o.| from orders o", orders),
            ("select orders.| from orders", orders),
            ("select o.| from Orders as o", orders),
            (
                "select l.| from \"Order Lines\" l",
                Some("sales.Order Lines"),
            ),
            (
                "select \"Order Lines\".| from \"Order Lines\"",
                Some("sales.Order Lines"),
            ),
            // A written schema stays.
            ("select o.| from archive.orders o", Some("archive.orders")),
            // The current schema does not have it.
            ("select i.| from invoices i", None),
            ("select o.| from \"Orders\" o", None),
            (
                "select invoices.| from invoices join archive.invoices i on true",
                Some("archive.invoices"),
            ),
            // The statement's own `with` takes the name.
            ("with orders as (select 1) select o.| from orders o", None),
            (
                "with totals as (select 1) select totals.| from totals",
                None,
            ),
            (
                "with totals as (select 1) select o.| from orders o, totals",
                orders,
            ),
            (
                "with orders as (select 1) select 1; select o.| from orders o",
                orders,
            ),
        ];
        for (marked, expected) in cases {
            let tables = ["orders", "Order Lines", "totals"];
            let table = table_at(Dialect::Postgres, marked, Some(&tables));
            assert_eq!(table.as_deref(), expected, "{marked}");
        }
    }

    #[test]
    fn resolves_names_by_the_rules_of_each_dialect() {
        use Dialect::{MySql, SqlServer};
        let cases = [
            (
                MySql,
                "select `l`.| from `my shop`.`Order Lines` l",
                Some("my shop.Order Lines"),
            ),
            (MySql, "select L.| from s.`order` l", Some("s.order")),
            // The exact alias wins where case matters.
            (MySql, "select A.| from s.x a join s.y A", Some("s.y")),
            // MySQL's comments and strings do not hide the table.
            (
                MySql,
                "select 'it\\'s', # it's\n o.| from s.Orders o",
                Some("s.Orders"),
            ),
            (MySql, "select o.| from ORDERS o", Some("sales.ORDERS")),
            (
                MySql,
                "with Orders as (select 1) select o.| from orders o",
                None,
            ),
            (
                SqlServer,
                "select [l].| from [dbo].[Order Lines] as L",
                Some("dbo.Order Lines"),
            ),
            (
                SqlServer,
                "select \"x y\".| from dbo.[a]]b] [X Y]",
                Some("dbo.a]b"),
            ),
            (
                SqlServer,
                "select orders.| from dbo.Orders",
                Some("dbo.Orders"),
            ),
            (
                SqlServer,
                "select [Order].| from dbo.[order]",
                Some("dbo.order"),
            ),
            (SqlServer, "select x.| from dbo.orders o", None),
        ];
        for (dialect, marked, expected) in cases {
            let table = table_at(dialect, marked, Some(&["orders"]));
            assert_eq!(table.as_deref(), expected, "{dialect} {marked}");
        }
    }
}
