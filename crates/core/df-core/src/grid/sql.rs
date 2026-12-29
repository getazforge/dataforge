//! The SELECT statements a table tab sends. The user's WHERE and ORDER BY text is sent
//! as typed, so what the tab shows is exactly what the server ran (GRD-003).

use std::borrow::Cow;

use df_driver_api::Engine;

use super::documents;
use super::quoting::quote_for;

#[derive(Debug)]
pub(super) struct TableQuery<'a> {
    /// Already quoted.
    pub table: &'a str,
    /// Decides how names are written and pages are cut.
    pub engine: Engine,
    pub filter: &'a str,
    pub order: &'a str,
    /// Primary-key column names; the default order.
    pub key: &'a [String],
    /// Read first with every row of a page, so each row can be edited by it.
    pub locator: Option<&'a str>,
}

impl TableQuery<'_> {
    /// `limit` rows starting at `offset` in the tab's order.
    pub fn page(&self, offset: u64, limit: usize) -> String {
        if self.engine == Engine::MongoDb {
            return documents::page(self, offset, limit);
        }
        let mut sql = self.select_page("");
        if self.engine == Engine::SqlServer {
            // T-SQL skips rows only after an order, even one that orders nothing.
            let order = self.order_by();
            let order = order.as_deref().unwrap_or("(select null)");
            sql.push_str(&format!(
                " order by {order} offset {offset} rows fetch next {limit} rows only"
            ));
            return sql;
        }
        if let Some(order) = self.order_by() {
            sql.push_str(&format!(" order by {order}"));
        }
        sql.push_str(&format!(" limit {limit}"));
        if offset > 0 {
            sql.push_str(&format!(" offset {offset}"));
        }
        sql
    }

    /// The last `limit` rows, newest first, read backwards along the primary key so the
    /// end of a large table costs one index scan. `None` when the tab has its own order
    /// or the table has no key.
    pub fn last_rows(&self, limit: usize) -> Option<String> {
        if !self.order.trim().is_empty() || self.key.is_empty() {
            return None;
        }
        if self.engine == Engine::MongoDb {
            return Some(documents::last(self, limit));
        }
        let order: Vec<String> = self
            .key
            .iter()
            .map(|k| format!("{} desc", self.quote(k)))
            .collect();
        let order = order.join(", ");
        Some(match self.engine {
            Engine::SqlServer => format!(
                "{} order by {order}",
                self.select_page(&format!("top ({limit}) "))
            ),
            _ => format!("{} order by {order} limit {limit}", self.select_page("")),
        })
    }

    /// Every row the tab's filter selects, in the tab's order: what an export writes.
    pub fn all(&self) -> String {
        if self.engine == Engine::MongoDb {
            return documents::all(self);
        }
        match self.order_by() {
            Some(order) => format!("{} order by {order}", self.select()),
            None => self.select(),
        }
    }

    pub fn count(&self) -> String {
        if self.engine == Engine::MongoDb {
            return documents::count(self);
        }
        // T-SQL's `count` is an `int`, which a large table overflows.
        let count = match self.engine {
            Engine::SqlServer => "count_big(*)",
            _ => "count(*)",
        };
        format!("select {count} from {}{}", self.table, self.where_clause())
    }

    fn select(&self) -> String {
        format!("select * from {}{}", self.table, self.where_clause())
    }

    /// The rows a page shows, led by the row locator when there is one. `top` is empty
    /// or T-SQL's row limit.
    fn select_page(&self, top: &str) -> String {
        let locator = match self.locator {
            // Bytes, read as the `0x` text a submit converts back.
            Some(locator) if self.engine == Engine::SqlServer => {
                format!("convert(varchar(18), {locator}, 1), ")
            }
            Some(locator) => format!("{}, ", self.quote(locator)),
            None => String::new(),
        };
        format!(
            "select {top}{locator}* from {}{}",
            self.table,
            self.where_clause()
        )
    }

    fn quote<'n>(&self, name: &'n str) -> Cow<'n, str> {
        quote_for(self.engine)(name)
    }

    fn where_clause(&self) -> String {
        match self.filter.trim() {
            "" => String::new(),
            filter => format!(" where {filter}"),
        }
    }

    fn order_by(&self) -> Option<String> {
        match self.order.trim() {
            "" if self.key.is_empty() => None,
            "" => Some(
                self.key
                    .iter()
                    .map(|k| self.quote(k))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            order => Some(order.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query<'a>(filter: &'a str, order: &'a str, key: &'a [String]) -> TableQuery<'a> {
        TableQuery {
            table: "sales.orders",
            engine: Engine::Postgres,
            filter,
            order,
            key,
            locator: None,
        }
    }

    #[test]
    fn first_page_follows_the_primary_key() {
        let key = ["id".to_owned()];
        assert_eq!(
            query("", "", &key).page(0, 501),
            "select * from sales.orders order by id limit 501"
        );
    }

    #[test]
    fn user_clauses_are_sent_as_typed() {
        let key = ["id".to_owned()];
        assert_eq!(
            query("status = 'paid'", "total desc, id", &key).page(1000, 11),
            "select * from sales.orders where status = 'paid' order by total desc, id limit 11 offset 1000"
        );
    }

    #[test]
    fn last_rows_read_the_key_backwards_only_in_key_order() {
        let key = ["a".to_owned(), "b".to_owned()];
        assert_eq!(
            query("", "", &key).last_rows(5).as_deref(),
            Some("select * from sales.orders order by a desc, b desc limit 5")
        );
        assert_eq!(query("", "total", &key).last_rows(5), None);
        assert_eq!(query("", "", &[]).last_rows(5), None);
    }

    #[test]
    fn pages_of_a_keyless_table_lead_with_the_locator_but_exports_do_not() {
        let located = TableQuery {
            locator: Some("ctid"),
            ..query("", "", &[])
        };
        assert_eq!(
            located.page(0, 11),
            "select ctid, * from sales.orders limit 11"
        );
        assert_eq!(located.all(), "select * from sales.orders");
    }

    #[test]
    fn key_columns_are_quoted_when_they_need_it() {
        let key = ["Order Id".to_owned()];
        assert_eq!(
            query("", "", &key).page(0, 2),
            "select * from sales.orders order by \"Order Id\" limit 2"
        );
    }

    #[test]
    fn mysql_pages_quote_names_in_backticks() {
        let key = ["Order Id".to_owned(), "line".to_owned()];
        let mysql = TableQuery {
            table: "`shop`.`orders`",
            engine: Engine::MySql,
            ..query("", "", &key)
        };
        assert_eq!(
            mysql.page(500, 501),
            "select * from `shop`.`orders` order by `Order Id`, `line` limit 501 offset 500"
        );
        assert_eq!(
            mysql.last_rows(5).as_deref(),
            Some("select * from `shop`.`orders` order by `Order Id` desc, `line` desc limit 5")
        );
    }

    fn mssql<'a>(filter: &'a str, order: &'a str, key: &'a [String]) -> TableQuery<'a> {
        TableQuery {
            table: "[dbo].[orders]",
            engine: Engine::SqlServer,
            ..query(filter, order, key)
        }
    }

    #[test]
    fn sql_server_pages_skip_and_fetch_after_the_key_or_the_users_order() {
        let key = ["Order Id".to_owned()];
        assert_eq!(
            mssql("", "", &key).page(0, 501),
            "select * from [dbo].[orders] order by [Order Id] \
             offset 0 rows fetch next 501 rows only"
        );
        assert_eq!(
            mssql("qty > 1", "total desc", &key).page(1000, 11),
            "select * from [dbo].[orders] where qty > 1 order by total desc \
             offset 1000 rows fetch next 11 rows only"
        );
    }

    #[test]
    fn sql_server_orders_a_keyless_page_by_nothing_and_reads_the_locator_as_text() {
        let located = TableQuery {
            locator: Some("%%physloc%%"),
            ..mssql("", "", &[])
        };
        assert_eq!(
            located.page(0, 11),
            "select convert(varchar(18), %%physloc%%, 1), * from [dbo].[orders] \
             order by (select null) offset 0 rows fetch next 11 rows only"
        );
        assert_eq!(located.all(), "select * from [dbo].[orders]");
    }

    #[test]
    fn sql_server_reads_the_last_rows_with_top() {
        let key = ["a".to_owned(), "b".to_owned()];
        assert_eq!(
            mssql("x = 1", "", &key).last_rows(5).as_deref(),
            Some("select top (5) * from [dbo].[orders] where x = 1 order by [a] desc, [b] desc")
        );
    }

    #[test]
    fn sql_server_counts_past_an_int() {
        assert_eq!(
            mssql("", "", &[]).count(),
            "select count_big(*) from [dbo].[orders]"
        );
    }

    #[test]
    fn count_applies_the_filter() {
        assert_eq!(
            query("x > 1", "", &[]).count(),
            "select count(*) from sales.orders where x > 1"
        );
    }
}
