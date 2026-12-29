//! The result tabs of one query tab: each run's rows open a new one or replace the
//! current one, unless it is pinned.

use std::collections::HashSet;

use df_driver_api::{ExecOutcome, RowSet};

use super::tab::StatementResult;

/// Title of a result whose statement names no table.
const UNNAMED: &str = "Result";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultTab {
    pub title: String,
    pub rows: RowSet,
}

/// The tabs in the order they were opened. The last one is the current one.
#[derive(Debug, Default)]
pub struct ResultTabs {
    tabs: Vec<ResultTab>,
    /// Titles of the pinned tabs; a title belongs to one tab at a time.
    pinned: HashSet<String>,
}

impl ResultTabs {
    pub fn tabs(&self) -> &[ResultTab] {
        &self.tabs
    }

    pub fn is_pinned(&self, ix: usize) -> bool {
        self.tabs
            .get(ix)
            .is_some_and(|tab| self.pinned.contains(&tab.title))
    }

    /// Keeps the tab at `ix`, if there is one, from being replaced by later runs.
    pub fn pin(&mut self, ix: usize) {
        if let Some(tab) = self.tabs.get(ix) {
            self.pinned.insert(tab.title.clone());
        }
    }

    pub fn unpin(&mut self, ix: usize) {
        if let Some(tab) = self.tabs.get(ix) {
            self.pinned.remove(&tab.title);
        }
    }

    /// Closes every tab that is not pinned.
    pub fn close_unpinned(&mut self) {
        self.tabs.retain(|tab| self.pinned.contains(&tab.title));
    }

    /// Shows the rows of a run, in a new tab or over the current one; a pinned current
    /// tab is never written over. A run that failed
    /// or has no result set leaves the tabs as they are: it belongs to the output log.
    pub fn show(&mut self, result: StatementResult, open_results_in_new_tab: bool) {
        let Ok(ExecOutcome::Rows(rows)) = result.outcome else {
            return;
        };
        if !open_results_in_new_tab && !self.is_pinned(self.tabs.len().wrapping_sub(1)) {
            self.tabs.pop();
        }
        let title = self.free_title(&title_of(&result.sql));
        self.tabs.push(ResultTab { title, rows });
    }

    /// Closes the tab at `ix`, if there is one.
    pub fn close(&mut self, ix: usize) {
        if ix < self.tabs.len() {
            let tab = self.tabs.remove(ix);
            self.pinned.remove(&tab.title);
        }
    }

    /// `name`, or `name 2`, `name 3`... when tabs already have it.
    fn free_title(&self, name: &str) -> String {
        let mut title = name.to_owned();
        let mut number = 1;
        while self.tabs.iter().any(|tab| tab.title == title) {
            number += 1;
            title = format!("{name} {number}");
        }
        title
    }
}

/// The first table the statement names, as `schema.table`.
fn title_of(sql: &str) -> String {
    let Some(first) = df_sql::references::table_references(sql).into_iter().next() else {
        return UNNAMED.to_owned();
    };
    match first.schema {
        Some(schema) => format!("{}.{}", schema.name, first.table.name),
        None => first.table.name,
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use df_driver_api::{DriverError, ErrorKind};

    use super::*;
    use crate::CoreError;

    fn run(sql: &str, outcome: Result<ExecOutcome, CoreError>) -> StatementResult {
        StatementResult {
            sql: sql.to_owned(),
            span: 0..sql.len(),
            line: 1,
            outcome,
            started_at: SystemTime::UNIX_EPOCH,
            elapsed: Duration::ZERO,
            notices: Vec::new(),
        }
    }

    fn rows(sql: &str) -> StatementResult {
        run(sql, Ok(ExecOutcome::Rows(RowSet::default())))
    }

    fn titles(tabs: &ResultTabs) -> Vec<&str> {
        tabs.tabs().iter().map(|tab| tab.title.as_str()).collect()
    }

    /// Runs as `(sql, open_results_in_new_tab)`, then the titles they leave.
    type Series = (&'static [(&'static str, bool)], &'static [&'static str]);

    #[test]
    fn titles_and_tabs_after_a_series_of_runs() {
        const A: &str = "select * from catalog.categories";
        const B: &str = "select * from sales.orders join sales.items using (id)";
        let cases: &[Series] = &[
            (
                &[(A, true), (A, true)],
                &["catalog.categories", "catalog.categories 2"],
            ),
            (
                &[(A, true), (A, true), (A, true)],
                &[
                    "catalog.categories",
                    "catalog.categories 2",
                    "catalog.categories 3",
                ],
            ),
            (&[(A, false), (A, false)], &["catalog.categories"]),
            (
                &[(A, true), (A, true), (A, false)],
                &["catalog.categories", "catalog.categories 2"],
            ),
            (&[(A, true), (B, false)], &["sales.orders"]),
            (
                &[(A, true), (B, true)],
                &["catalog.categories", "sales.orders"],
            ),
            (&[("select * from Users", true)], &["users"]),
            (
                &[("select 1", true), ("select 2", true)],
                &["Result", "Result 2"],
            ),
        ];
        for (runs, expected) in cases {
            let mut tabs = ResultTabs::default();
            for (sql, new_tab) in *runs {
                tabs.show(rows(sql), *new_tab);
            }
            assert_eq!(titles(&tabs), *expected, "{runs:?}");
        }
    }

    #[test]
    fn closing_a_tab_leaves_the_others_and_frees_its_title() {
        let cases: &[(usize, &[&str])] = &[
            (0, &["s.a 2", "s.b"]),
            (1, &["s.a", "s.b"]),
            (2, &["s.a", "s.a 2"]),
            (3, &["s.a", "s.a 2", "s.b"]),
        ];
        for (ix, expected) in cases {
            let mut tabs = ResultTabs::default();
            for sql in [
                "select * from s.a",
                "select * from s.a",
                "select * from s.b",
            ] {
                tabs.show(rows(sql), true);
            }
            tabs.close(*ix);
            assert_eq!(titles(&tabs), *expected, "{ix}");
        }

        let mut tabs = ResultTabs::default();
        tabs.show(rows("select * from s.a"), true);
        tabs.close(0);
        tabs.show(rows("select * from s.a"), true);
        assert_eq!(titles(&tabs), ["s.a"]);
    }

    fn pins(tabs: &ResultTabs) -> Vec<bool> {
        (0..tabs.tabs().len())
            .map(|ix| tabs.is_pinned(ix))
            .collect()
    }

    #[test]
    fn a_pinned_tab_is_not_replaced_until_unpinned() {
        let mut tabs = ResultTabs::default();
        tabs.show(rows("select * from s.a"), false);
        tabs.pin(0);

        tabs.show(rows("select * from s.a"), false);
        assert_eq!(titles(&tabs), ["s.a", "s.a 2"]);
        assert_eq!(pins(&tabs), [true, false]);

        tabs.show(rows("select * from s.b"), false);
        assert_eq!(titles(&tabs), ["s.a", "s.b"]);

        tabs.close(1);
        tabs.unpin(0);
        tabs.show(rows("select * from s.c"), false);
        assert_eq!(titles(&tabs), ["s.c"]);
    }

    #[test]
    fn closing_a_pinned_tab_drops_its_pin() {
        let mut tabs = ResultTabs::default();
        tabs.show(rows("select * from s.a"), true);
        tabs.pin(0);
        tabs.close(0);
        tabs.show(rows("select * from s.a"), true);

        assert_eq!(titles(&tabs), ["s.a"]);
        assert_eq!(pins(&tabs), [false]);
    }

    #[test]
    fn closing_the_unpinned_tabs_keeps_the_pinned_ones_in_order() {
        let mut tabs = ResultTabs::default();
        for sql in [
            "select * from s.a",
            "select * from s.b",
            "select * from s.c",
        ] {
            tabs.show(rows(sql), true);
        }
        tabs.pin(0);
        tabs.pin(2);
        // Past the last tab there is nothing to pin.
        tabs.pin(3);
        tabs.close_unpinned();

        assert_eq!(titles(&tabs), ["s.a", "s.c"]);
        assert_eq!(pins(&tabs), [true, true]);
    }

    #[test]
    fn a_run_without_rows_takes_no_tab() {
        let outcomes: [fn() -> Result<ExecOutcome, CoreError>; 2] = [
            || Err(DriverError::new(ErrorKind::Server, "relation does not exist").into()),
            || Ok(ExecOutcome::Command { rows_affected: 1 }),
        ];
        for outcome in outcomes {
            for new_tab in [true, false] {
                let mut tabs = ResultTabs::default();
                tabs.show(rows("select * from s.kept"), true);
                tabs.show(run("select * from s.other", outcome()), new_tab);
                assert_eq!(titles(&tabs), ["s.kept"]);
            }
        }
    }
}
