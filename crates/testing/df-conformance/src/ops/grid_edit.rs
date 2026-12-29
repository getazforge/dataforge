//! `grid_edit`: change cells, add and delete rows in a table tab, revert some of the
//! pending changes, submit the rest and, in manual mode, end the transaction.

use anyhow::anyhow;
use df_core::grid::{Dml, Window};
use df_core::{ParamValues, TableGrid};

use super::{
    Check, DEFAULT_PAGE_SIZE, OpError, OpOutcome, OpResult, Params, Probe, open_grid, open_session,
    probe_state, report_checks,
};
use crate::case::Case;
use crate::env::Env;

/// A change as a case writes it.
#[derive(Debug)]
enum Edit {
    Update { row: Target, set: ParamValues },
    Insert(ParamValues),
    Delete(Target),
}

/// The row a change is about, as the user picks it in the grid.
#[derive(Debug)]
enum Target {
    /// 0-based position in the window.
    Index(usize),
    /// The row whose cells show these values.
    Values(ParamValues),
}

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&[
        "table",
        "collection",
        "row",
        "key",
        "row_index",
        "set",
        "changes",
        "revert",
        "tx_mode",
        "then",
    ])?;
    let then = params.opt_str("then")?;
    if let Some(other) = then.filter(|t| !matches!(*t, "commit" | "rollback")) {
        return Err(OpError::Pending(format!(
            "`then: {other}` is not implemented yet"
        )));
    }
    let edits = edits(params)?;
    let mut grid = open_grid(
        env,
        open_session(env, None).await?,
        &table(env, params)?,
        DEFAULT_PAGE_SIZE,
    )
    .await?;
    grid.set_tx_mode(params.tx_mode()?);
    let opening = grid.take_sent();

    let rejected = apply(&mut grid, &edits)?;
    let mut reverts = params.indexes("revert")?;
    reverts.sort_unstable_by(|a, b| b.cmp(a));
    for index in reverts {
        grid.revert(index)
            .ok_or_else(|| anyhow!("no pending change {index} to revert"))?;
    }
    let pending = grid.pending().len();
    let preview = grid.preview();
    let sent_while_pending = grid.take_sent();

    let submitted = grid.submit().await;
    let open_after_submit = grid.tx_state().is_open();
    let second_session = match open_after_submit {
        true => probe_state(env, case).await?,
        false => None,
    };
    let submit_sent = grid.take_sent();
    let ended = match then {
        Some("commit") => Some(grid.commit().await),
        Some(_) => Some(grid.rollback().await),
        None => None,
    };
    let end_sent = grid.take_sent();

    let seen = Seen {
        grid: &grid,
        edits: &edits,
        rejected: rejected.as_deref(),
        pending,
        preview: &preview,
        sent_while_pending: &sent_while_pending,
        submit_sent: &submit_sent,
        submitted: submitted.is_ok(),
        open_after_submit,
        second_session: second_session.as_ref(),
        end_sent: &end_sent,
        ended: ended.as_ref().is_some_and(Result::is_ok),
    };
    let mut rejection_checked = false;
    let report = report_checks(case, |line| {
        let check = seen.check(line)?;
        rejection_checked |= line.contains(" is rejected ");
        Some(check)
    });
    let error = submitted
        .err()
        .or(ended.and_then(Result::err))
        .map(|e| e.to_string())
        // A refused edit no report line expects is an error the case did not foresee.
        .or(rejected.filter(|_| !rejection_checked));
    Ok(OpOutcome {
        sent: [opening, sent_while_pending, submit_sent, end_sent].concat(),
        error,
        report,
        ..OpOutcome::default()
    })
}

/// The table the tab opens; a `collection` is of the data source's database.
fn table(env: &Env, params: &Params<'_>) -> Result<String, OpError> {
    if params.has("collection") {
        let database = env.default_profile().config.database;
        return Ok(format!("{database}.{}", params.str("collection")?));
    }
    Ok(params.str("table")?.to_owned())
}

/// `set` on one row (`row`, `key` or `row_index`), then each of `changes`.
fn edits(params: &Params<'_>) -> Result<Vec<Edit>, OpError> {
    let mut edits = Vec::new();
    if params.has("set") {
        edits.push(Edit::Update {
            row: target(params)?,
            set: params.values("set")?,
        });
    }
    for item in params.mappings("changes")? {
        item.only(&["insert", "update", "delete"])?;
        let edit = if item.has("insert") {
            Edit::Insert(item.values("insert")?)
        } else if item.has("update") {
            let update = item.mapping("update")?;
            update.only(&["key", "row", "row_index", "set"])?;
            Edit::Update {
                row: target(&update)?,
                set: update.values("set")?,
            }
        } else {
            let delete = item.mapping("delete")?;
            delete.only(&["key", "row", "row_index"])?;
            Edit::Delete(target(&delete)?)
        };
        edits.push(edit);
    }
    Ok(edits)
}

fn target(params: &Params<'_>) -> Result<Target, OpError> {
    if params.has("row_index") {
        return Ok(Target::Index(usize::try_from(params.u64("row_index")?)?));
    }
    let key = if params.has("row") { "row" } else { "key" };
    Ok(Target::Values(params.values(key)?))
}

/// Applies the edits as the user would; the first one the grid refuses stops them
/// and its message is returned.
fn apply(grid: &mut TableGrid, edits: &[Edit]) -> Result<Option<String>, OpError> {
    for edit in edits {
        let applied = match edit {
            Edit::Update { row, set } => {
                let index = row_index(grid.window(), row)?;
                set.iter()
                    .try_for_each(|(column, value)| grid.edit_cell(index, column, value.clone()))
            }
            Edit::Insert(values) => grid.insert_row(values.clone().into_iter().collect()),
            Edit::Delete(row) => {
                let index = row_index(grid.window(), row)?;
                grid.delete_row(index)
            }
        };
        if let Err(refused) = applied {
            return Ok(Some(refused.to_string()));
        }
    }
    Ok(None)
}

fn row_index(window: &Window, target: &Target) -> Result<usize, OpError> {
    match target {
        Target::Index(index) => Ok(*index),
        Target::Values(values) => find_row(window, values)
            .ok_or_else(|| OpError::Failed(anyhow!("no row {values:?} in the grid"))),
    }
}

/// The first window row whose cells show `values`.
pub(super) fn find_row(window: &Window, values: &ParamValues) -> Option<usize> {
    window.rows.iter().position(|row| {
        values.iter().all(|(column, value)| {
            let index = window.columns.iter().position(|c| c.name == *column);
            index.is_some_and(|i| row.get(i) == Some(value))
        })
    })
}

/// What the run showed, for the report lines.
struct Seen<'a> {
    grid: &'a TableGrid,
    edits: &'a [Edit],
    rejected: Option<&'a str>,
    /// Pending changes just before submit.
    pending: usize,
    preview: &'a [Dml],
    sent_while_pending: &'a [String],
    submit_sent: &'a [String],
    submitted: bool,
    open_after_submit: bool,
    second_session: Option<&'a Probe>,
    end_sent: &'a [String],
    ended: bool,
}

impl Seen<'_> {
    fn check(&self, line: &str) -> Option<Check> {
        if let Some(labels) = line.strip_prefix("the editor lists ") {
            let shown = self
                .edited_column()
                .and_then(|c| self.grid.allowed_values(c));
            let shown = shown.map(|l| l.join(", ")).unwrap_or_default();
            return Some(Check::equals(labels, &shown));
        }
        if let Some(value) = line
            .strip_suffix(" is rejected with a message and no statement is sent")
            .and_then(|v| v.strip_prefix('\'')?.strip_suffix('\''))
        {
            let sent = self.sent_while_pending.len() + self.submit_sent.len();
            return Some(Check::new(
                self.rejected.is_some_and(|m| m.contains(value)) && sent == 0,
                format!(
                    "refused with {:?}; statements sent after opening: {sent}",
                    self.rejected
                ),
            ));
        }
        if let Some(count) = line
            .strip_prefix(
                "after submit the tab shows an open transaction; a second session counts ",
            )
            .and_then(|rest| rest.strip_suffix(" rows"))
        {
            let seen = self.second_session.map(|p| p.seen.as_str());
            return Some(Check::new(
                self.open_after_submit && seen == Some(count),
                format!(
                    "transaction open: {}; second session counts {seen:?}",
                    self.open_after_submit
                ),
            ));
        }
        match line {
            "the grid is read-only, or the edit is rejected with a message naming the missing key, before any statement is sent" => {
                Some(self.check_keyless_refusal())
            }
            "the change is shown as pending until submitted and the DML preview lists exactly this statement" => {
                Some(self.check_preview())
            }
            "after rollback the grid reloads without the row" => Some(self.check_reload()),
            _ => None,
        }
    }

    /// The edit was refused for want of a primary key, and nothing was sent for it.
    fn check_keyless_refusal(&self) -> Check {
        let sent = self.sent_while_pending.len() + self.submit_sent.len();
        Check::new(
            self.rejected.is_some_and(|m| m.contains("no primary key")) && sent == 0,
            format!(
                "refused with {:?}; statements sent after opening: {sent}",
                self.rejected
            ),
        )
    }

    /// The first column of the first update, the cell the editor was opened on.
    fn edited_column(&self) -> Option<&str> {
        self.edits.iter().find_map(|edit| match edit {
            Edit::Update { set, .. } => set.keys().next().map(String::as_str),
            _ => None,
        })
    }

    fn check_preview(&self) -> Check {
        let previewed: Vec<&str> = self.preview.iter().map(|d| d.sql.as_str()).collect();
        let sent_as_previewed = previewed
            .iter()
            .all(|sql| self.submit_sent.iter().any(|s| s == sql));
        Check::new(
            self.sent_while_pending.is_empty()
                && self.pending == 1
                && previewed.len() == 1
                && self.submitted
                && sent_as_previewed
                && self.grid.pending().is_empty(),
            format!(
                "pending before submit: {}, sent before submit: {:?}; preview: {previewed:?}; \
                 submitted as previewed: {sent_as_previewed}; pending after: {}",
                self.pending,
                self.sent_while_pending,
                self.grid.pending().len()
            ),
        )
    }

    fn check_reload(&self) -> Check {
        let window = self.grid.window();
        let reloaded = self.end_sent.iter().any(|sql| sql.starts_with("select "));
        let inserted_shown = self.edits.iter().any(|edit| match edit {
            Edit::Insert(values) => find_row(window, values).is_some(),
            _ => false,
        });
        Check::new(
            self.ended && !self.grid.tx_state().is_open() && reloaded && !inserted_shown,
            format!(
                "ended: {}; reloaded: {reloaded}; inserted row shown: {inserted_shown}; rows: {:?}",
                self.ended, window.rows
            ),
        )
    }
}
