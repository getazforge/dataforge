//! The SELECT statements a table tab sends. The user's WHERE and ORDER BY text is sent
//! as typed, so what the tab shows is exactly what the server ran (GRD-003).

use super::quoting::Quote;

#[derive(Debug)]
pub(super) struct TableQuery<'a> {
    /// Already quoted.
    pub table: &'a str,
    /// How the engine writes the names the tab adds.
    pub quote: Quote,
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
        let mut sql = self.select_page();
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
        let order: Vec<String> = self
            .key
            .iter()
            .map(|k| format!("{} desc", (self.quote)(k)))
            .collect();
        Some(format!(
            "{} order by {} limit {limit}",
            self.select_page(),
            order.join(", ")
        ))
    }

    /// Every row the tab's filter selects, in the tab's order: what an export writes.
    pub fn all(&self) -> String {
        match self.order_by() {
            Some(order) => format!("{} order by {order}", self.select()),
            None => self.select(),
        }
    }

    pub fn count(&self) -> String {
        format!("select count(*) from {}{}", self.table, self.where_clause())
    }

    fn select(&self) -> String {
        format!("select * from {}{}", self.table, self.where_clause())
    }

    /// The rows a page shows, led by the row locator when there is one.
    fn select_page(&self) -> String {
        match self.locator {
            Some(locator) => format!(
                "select {}, * from {}{}",
                (self.quote)(locator),
                self.table,
                self.where_clause()
            ),
            None => self.select(),
        }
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
                    .map(|k| (self.quote)(k))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            order => Some(order.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::Engine;

    use super::*;
    use crate::grid::quoting::quote_for;

    fn query<'a>(filter: &'a str, order: &'a str, key: &'a [String]) -> TableQuery<'a> {
        TableQuery {
            table: "sales.orders",
            quote: quote_for(Engine::Postgres),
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
            quote: quote_for(Engine::MySql),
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

    #[test]
    fn count_applies_the_filter() {
        assert_eq!(
            query("x > 1", "", &[]).count(),
            "select count(*) from sales.orders where x > 1"
        );
    }
}
