//! One module per `action.op`. Each drives DataForge's core the way the UI would and
//! returns what the app sent, the error it surfaced, its measurements and one check
//! per `expect.report` line.

mod cancel;
mod close_project;
mod close_tab;
mod compare_structure;
mod complete;
mod connect;
mod connection_form;
mod create_table;
mod ddl_source;
mod diagram;
mod disconnect;
mod drop_object;
mod dump_restore;
mod edit_routine_source;
mod editor;
mod explain;
mod export;
mod generate_ddl;
mod goto_object;
mod grid_aggregate;
mod grid_edit;
mod grid_filter_sort;
mod grid_find;
mod grid_goto_row;
mod grid_navigate_related;
mod grid_show_query;
mod history;
mod import;
mod inspect;
mod introspect;
mod key_edit;
mod keymap;
mod layout_roundtrip;
mod list_drivers;
mod local_history;
mod locate_setting;
mod log_capture;
mod modify_index;
mod modify_table;
mod modify_view;
mod object_actions;
mod open_connections;
mod open_table;
mod open_value_panel;
mod params;
mod refactor;
mod reformat;
mod restart_app;
mod run_script;
mod run_statement;
mod run_twice;
mod save_connection;
mod sessions;
mod switch_schema;
mod test_connection;
mod trivial_query;

use std::collections::BTreeMap;

use df_core::{QueryTab, ScriptRun, TableGrid, TxMode};
use df_driver_api::{ConnectionConfig, Engine, Session};

use crate::case::Case;
use crate::env::Env;
pub use params::Params;

/// Why an operation did not produce an outcome.
#[derive(Debug)]
pub enum OpError {
    /// Not implemented yet: the case is reported pending, never passed.
    Pending(String),
    Failed(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for OpError {
    fn from(err: E) -> Self {
        Self::Failed(err.into())
    }
}

pub type OpResult = Result<OpOutcome, OpError>;

#[derive(Debug, Default)]
pub struct OpOutcome {
    /// Every statement DataForge sent, in order.
    pub sent: Vec<String>,
    /// The error DataForge surfaced to the user, as shown.
    pub error: Option<String>,
    /// One entry per `expect.report` line, in the same order; `None` when the op has
    /// no check for that line yet.
    pub report: Vec<Option<Check>>,
    /// The file the operation produced, compared with `expect.golden`.
    pub output: Option<Vec<u8>>,
    /// Values for `expect.limits`, under the same names.
    pub measured: BTreeMap<String, f64>,
    /// When set, `expect.state` runs through this DataForge session instead of the
    /// native client: the case is about the connection itself.
    pub state_session: Option<Box<dyn Session>>,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub ok: bool,
    pub detail: String,
}

impl Check {
    pub fn new(ok: bool, detail: impl Into<String>) -> Self {
        Self {
            ok,
            detail: detail.into(),
        }
    }

    /// Passes when `actual` equals the expected report line.
    pub fn equals(expected: &str, actual: &str) -> Self {
        Self::new(expected == actual, format!("app reports: {actual}"))
    }
}

/// Runs the case's operation, or says why it is pending.
pub async fn run(env: &Env, case: &Case) -> OpResult {
    let params = Params::new(&case.action.params);
    match case.action.op.as_str() {
        "cancel" => cancel::run(env, case, &params).await,
        "close_project" => close_project::run(env, case, &params),
        "close_tab" => close_tab::run(env, case, &params).await,
        "compare_structure" => compare_structure::run(env, case, &params).await,
        "complete" => complete::run(env, case, &params).await,
        "connect" => connect::run(env, case, &params).await,
        "create_table" => create_table::run(env, case, &params).await,
        "ddl_source_introspect" => ddl_source::introspect(env, case, &params).await,
        "apply_ddl" => ddl_source::apply(env, case, &params).await,
        "delete_ddl_source" => ddl_source::delete(env, case, &params),
        "diagram_close" => diagram::close(case, &params),
        "diagram_new_column" => diagram::new_column(env, case, &params).await,
        "diagram_remove_node" => diagram::remove_node(env, case, &params).await,
        "connection_form" => connection_form::form(case, &params),
        "data_source_from_url" => connection_form::from_url(case, &params),
        "data_source_from_file" => connection_form::from_file(case, &params),
        "data_source_copy_paste" => connection_form::copy_paste(env, case, &params),
        "explorer_paste" => connection_form::paste(case, &params),
        "disconnect" => disconnect::run(env, case, &params).await,
        "drop_object" => drop_object::run(env, case, &params).await,
        "explain" => explain::run(env, case, &params).await,
        "edit_routine_source" => edit_routine_source::run(env, case, &params).await,
        "dump" => dump_restore::dump_scope(case, &params),
        "dump_restore" => dump_restore::run(env, case, &params).await,
        "editor_find"
        | "editor_replace_all"
        | "editor_toggle_line_comment"
        | "editor_duplicate_line"
        | "editor_toggle_case"
        | "editor_select_all_occurrences"
        | "editor_join_lines" => editor::run(case, &params),
        "export" => export::run(env, case, &params).await,
        "generate_ddl" => generate_ddl::run(env, case, &params).await,
        "goto_object" => goto_object::run(env, case, &params).await,
        "grid_aggregate" => grid_aggregate::run(env, case, &params).await,
        "grid_edit" => grid_edit::run(env, case, &params).await,
        "grid_filter_sort" => grid_filter_sort::run(env, case, &params).await,
        "grid_find" => grid_find::run(env, case, &params).await,
        "grid_goto_row" => grid_goto_row::run(env, case, &params).await,
        "grid_show_query" => grid_show_query::run(env, case, &params).await,
        "grid_navigate_related" => grid_navigate_related::run(env, case, &params).await,
        "history" => history::run(env, case, &params).await,
        "import" => import::run(env, case, &params).await,
        "import_preview" => import::preview(env, case, &params).await,
        "inspect" => inspect::run(env, case, &params).await,
        "introspect" => introspect::run(env, case, &params).await,
        "modify_index" => modify_index::run(env, case, &params).await,
        "modify_table" => modify_table::run(env, case, &params).await,
        "modify_view" => modify_view::run(env, case, &params).await,
        "key_edit" => key_edit::run(env, &params).await,
        "keymap_compare" => keymap::run(case, &params),
        "layout_roundtrip" => layout_roundtrip::run(env, case, &params),
        "list_drivers" => list_drivers::run(env, case, &params).await,
        "local_history" => local_history::run(env, case, &params),
        "locate_setting" => locate_setting::run(case, &params),
        "object_actions" => object_actions::run(env, case, &params).await,
        "open_connections" => open_connections::run(env, case, &params).await,
        "open_table" => open_table::run(env, case, &params).await,
        "open_value_panel" => open_value_panel::run(env, case, &params).await,
        "reformat" => reformat::run(env, case, &params).await,
        "refactor_extract_cte" | "refactor_inline" | "refactor_rename" => {
            refactor::run(env, case, &params).await
        }
        "restart_app" => restart_app::run(env, case, &params),
        "run_script" => run_script::run(env, case, &params).await,
        "run_statement" => run_statement::run(env, case, &params).await,
        "run_twice" => run_twice::run(env, case, &params).await,
        "sessions" => sessions::run(env, case, &params).await,
        "switch_schema" => switch_schema::run(env, case, &params).await,
        "save_connection" => save_connection::run(env, case, &params).await,
        "test_connection" => test_connection::run(env, case, &params).await,
        other => Err(OpError::Pending(format!(
            "operation `{other}` is not implemented yet"
        ))),
    }
}

/// Builds the report checks: `check` answers each expected line it knows. A line it
/// does not know stays unchecked, which keeps the case pending: never passed.
pub fn report_checks(case: &Case, check: impl FnMut(&str) -> Option<Check>) -> Vec<Option<Check>> {
    case.expect
        .report
        .iter()
        .map(String::as_str)
        .map(check)
        .collect()
}

/// Resident memory of this process in MB (Linux only).
pub fn rss_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: f64 = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some(kb / 1024.0)
}

/// `schema.table` as written in a case.
pub fn split_table(qualified: &str) -> Result<(&str, &str), OpError> {
    qualified.split_once('.').ok_or_else(|| {
        OpError::Failed(anyhow::anyhow!(
            "table `{qualified}` is not schema-qualified"
        ))
    })
}

/// Opens a DataForge session on the case's data source (or the default one).
pub async fn open_session(
    env: &Env,
    data_source: Option<&str>,
) -> Result<Box<dyn Session>, OpError> {
    let profile = match data_source {
        Some(name) => env.profile(name)?,
        None => env.default_profile(),
    };
    Ok(df_core::open_session(&profile, env.secrets.as_ref()).await?)
}

/// Rows per page when a case does not say: the first batch of a table tab.
pub const DEFAULT_PAGE_SIZE: usize = 500;

/// A case's table as schema and name on the data source `config`. A SQLite case names a
/// table of the file itself without its schema, `main`; a SQL Server case may put the
/// data source's database first.
pub fn table_of<'a>(
    config: &ConnectionConfig,
    table: &'a str,
) -> Result<(&'a str, &'a str), OpError> {
    match config.engine {
        Engine::Sqlite if !table.contains('.') => Ok(("main", table)),
        Engine::SqlServer if table.matches('.').count() == 2 => {
            let (database, rest) = split_table(table)?;
            if database != config.database {
                return Err(OpError::Failed(anyhow::anyhow!(
                    "table `{table}` is in database `{database}`, but the data source is on `{}`",
                    config.database
                )));
            }
            split_table(rest)
        }
        _ => split_table(table),
    }
}

/// A table tab on an already open session of the case's engine.
pub async fn open_grid(
    env: &Env,
    session: Box<dyn Session>,
    table: &str,
    page_size: usize,
) -> Result<TableGrid, OpError> {
    let config = env.default_profile().config;
    let (schema, name) = table_of(&config, table)?;
    Ok(TableGrid::open(session, config.engine, schema, name, page_size).await?)
}

/// A query tab on the default data source, named after it.
pub async fn open_query_tab(env: &Env, mode: TxMode, read_only: bool) -> Result<QueryTab, OpError> {
    let mut profile = env.default_profile();
    profile.config.read_only = read_only;
    let session = df_core::open_session(&profile, env.secrets.as_ref()).await?;
    Ok(QueryTab::new(session, &profile.config, mode))
}

/// The first error of a run, as the app shows it.
pub fn first_error(run: &ScriptRun) -> Option<String> {
    run.first_error().map(ToString::to_string)
}

/// The statements a single-transaction script run sent, written as its preview shows
/// them: without the `begin` and `commit` or `rollback` around them.
pub fn script_of(sent: &[String]) -> String {
    let statements = match sent {
        [first, statements @ .., last]
            if first == "begin" && (last == "commit" || last == "rollback") =>
        {
            statements
        }
        _ => sent,
    };
    statements
        .iter()
        .map(|statement| format!("{statement};"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What another session sees now, through the case's first state query, with the
/// value that query is expected to end with.
pub async fn probe_state(env: &Env, case: &Case) -> Result<Option<Probe>, OpError> {
    let Some(state) = case.expect.state.first() else {
        return Ok(None);
    };
    let expected = state
        .expected_rows()
        .into_iter()
        .next()
        .and_then(|row| row.into_iter().next().flatten());
    Ok(Some(Probe {
        seen: env.native.value(&state.query).await?,
        expected,
    }))
}

#[derive(Debug)]
pub struct Probe {
    pub seen: String,
    pub expected: Option<String>,
}

/// English plural for report lines: `1 key`, `2 columns`, `1 index`, `2 indexes`.
pub fn count_of(count: usize, noun: &str) -> String {
    match (count, noun) {
        (1, _) => format!("1 {noun}"),
        (_, "index") => format!("{count} indexes"),
        _ => format!("{count} {noun}s"),
    }
}

#[cfg(test)]
mod tests {
    use df_driver_api::SslMode;

    use super::*;

    fn named(config: &ConnectionConfig, table: &str) -> Result<String, String> {
        match table_of(config, table) {
            Ok((schema, name)) => Ok(format!("{schema} {name}")),
            Err(OpError::Failed(error)) => Err(error.to_string()),
            Err(OpError::Pending(reason)) => Err(reason),
        }
    }

    #[test]
    fn takes_the_data_sources_database_out_of_a_sql_server_name() {
        let config = ConnectionConfig {
            name: "mssql".to_owned(),
            engine: Engine::SqlServer,
            host: String::new(),
            host_addr: None,
            port: 0,
            database: "shop".to_owned(),
            user: None,
            read_only: false,
            ssl_mode: SslMode::Disable,
            properties: Vec::new(),
            trusted_certificate: None,
        };
        for table in ["shop.dbo.t", "dbo.t"] {
            assert_eq!(named(&config, table), Ok("dbo t".to_owned()), "{table}");
        }
        assert_eq!(
            named(&config, "master.dbo.t"),
            Err(
                "table `master.dbo.t` is in database `master`, but the data source is on `shop`"
                    .to_owned()
            )
        );
    }
}
