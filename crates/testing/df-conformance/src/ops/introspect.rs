//! `introspect`: list the explorer's top level, or a schema, optionally after an
//! external change and a refresh, and expand tables.

use std::time::Instant;

use df_core::Explorer;
use df_driver_api::{SchemaObjects, TableDetails};

use super::{Check, OpError, OpOutcome, OpResult, Params, count_of, open_session, report_checks};
use crate::case::Case;
use crate::env::{Env, MONGODB_ENGINE, fixtures};

/// Catalog objects that hold column definitions or routine source: listing a schema
/// must not read them (EXP-008).
const DETAIL_CATALOGS: &[&str] = &[
    "pg_attribute",
    "information_schema.columns",
    "prosrc",
    "pg_get_functiondef",
    "pg_get_viewdef",
];

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&[
        "data_source",
        "database",
        "schema",
        "external_change",
        "refresh",
        "expand",
    ])?;
    if case.engine == MONGODB_ENGINE {
        return collections(env, case, params).await;
    }
    let Some(schema) = params.opt_str("schema")? else {
        return top_level(env, case, params).await;
    };
    if let Some(mode) = params.opt_str("refresh")?.filter(|m| *m != "normal") {
        return Err(OpError::Pending(format!(
            "refresh mode `{mode}` is not implemented yet"
        )));
    }
    let expand = params.strings("expand")?;
    let mut explorer = open_explorer(env, params).await?;
    let mut outcome = OpOutcome::default();

    explorer.schema(schema).await?;
    let listing_sql = explorer.take_sent();
    if let Some(change) = params.opt_str("external_change")? {
        env.native.batch(change).await?;
        if params.opt_str("refresh")?.is_some() {
            explorer.refresh(schema).await?;
        }
    }
    let objects = explorer.schema(schema).await?.clone();
    let mut expanded = Vec::new();
    for table in tables_to_expand(&expand, case, schema)? {
        let details = explorer.table(schema, &table).await?.clone();
        expanded.push((table, details));
    }
    outcome.sent = [listing_sql.clone(), explorer.take_sent()].concat();

    if case.expect.limits.contains_key("expand_10k_tables_ms_max") {
        outcome.measured.insert(
            "expand_10k_tables_ms_max".into(),
            measure_ten_k_listing(env).await?,
        );
    }
    let seen = Seen {
        schema,
        objects: &objects,
        expanded: &expanded,
        listing_sql: &listing_sql,
    };
    outcome.report = report_checks(case, |line| seen.check(line));
    Ok(outcome)
}

/// Lists the collections of a database, lets another client create one and refreshes. The
/// case's setup ran before the explorer opened, so it is undone and done again in between.
async fn collections(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["database", "refresh"])?;
    let mode = params.str("refresh")?;
    if mode != "normal" {
        return Err(OpError::Pending(format!(
            "refresh mode `{mode}` is not implemented yet"
        )));
    }
    let database = params.str("database")?;
    let mut explorer = open_explorer(env, params).await?;
    for statement in &case.teardown {
        env.native.batch(statement).await?;
    }
    let before = explorer.schema(database).await?.clone();
    for statement in &case.setup {
        env.native.batch(statement).await?;
    }
    let after = explorer.refresh(database).await?.clone();
    let report = report_checks(case, |line| {
        let name = line.strip_prefix("the collection list contains ")?;
        let lists = |objects: &SchemaObjects| objects.tables.iter().any(|t| t.name == name);
        let (before, after) = (lists(&before), lists(&after));
        Some(Check::new(
            !before && after,
            format!("listed before it was created: {before}; after a refresh: {after}"),
        ))
    });
    Ok(OpOutcome {
        sent: explorer.take_sent(),
        report,
        ..OpOutcome::default()
    })
}

/// An explorer on the case's data source. `new` is one with nothing configured: the
/// default profile as it is.
async fn open_explorer(env: &Env, params: &Params<'_>) -> Result<Explorer, OpError> {
    let mut profile = match params.opt_str("data_source")? {
        None | Some("new") => env.default_profile(),
        Some(name) => env.profile(name)?,
    };
    if let Some(database) = params.opt_str("database")? {
        profile.config.database = database.to_owned();
    }
    let session = df_core::open_session(&profile, env.secrets.as_ref()).await?;
    Ok(Explorer::new(session))
}

/// Lists the schemas as the tree first shows them, then again with system schemas on.
async fn top_level(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["data_source", "database"])?;
    let mut explorer = open_explorer(env, params).await?;
    let listed = explorer.schemas().await?;
    explorer.show_system_schemas(true);
    let with_system = explorer.schemas().await?;
    Ok(OpOutcome {
        sent: explorer.take_sent(),
        report: report_checks(case, |line| check_top_level(line, &listed, &with_system)),
        ..OpOutcome::default()
    })
}

/// Checks "schemas listed: a, b; c and d only when system schemas are enabled": the
/// default listing is exactly the first names, and enabling adds exactly the others.
fn check_top_level(line: &str, listed: &[String], with_system: &[String]) -> Option<Check> {
    let (users, system) = line
        .strip_prefix("schemas listed: ")?
        .strip_suffix(" only when system schemas are enabled")?
        .split_once("; ")?;
    let users: Vec<&str> = users.split(", ").collect();
    let mut enabled: Vec<&str> = users.iter().copied().chain(system.split(" and ")).collect();
    let mut actual: Vec<&str> = with_system.iter().map(String::as_str).collect();
    enabled.sort_unstable();
    actual.sort_unstable();
    Some(Check::new(
        listed == users && actual == enabled,
        format!(
            "listed: {}; with system schemas: {}",
            listed.join(", "),
            with_system.join(", ")
        ),
    ))
}

/// What the explorer showed, for checking report lines.
struct Seen<'a> {
    schema: &'a str,
    objects: &'a SchemaObjects,
    expanded: &'a [(String, TableDetails)],
    /// Statements sent while listing the schema, before any expansion.
    listing_sql: &'a [String],
}

impl Seen<'_> {
    fn details_of(&self, table: &str) -> Option<&TableDetails> {
        self.expanded
            .iter()
            .find(|(name, _)| name == table)
            .map(|(_, details)| details)
    }

    fn check(&self, line: &str) -> Option<Check> {
        let (schema, objects) = (self.schema, self.objects);
        if line.starts_with("tables: ") {
            return Some(Check::equals(line, &describe_schema(objects)));
        }
        if line == "listing the schema's objects issues no query for column or source text" {
            let offending = self
                .listing_sql
                .iter()
                .filter(|sql| reads_details(sql))
                .count();
            return Some(Check::new(
                offending == 0,
                format!("detail queries while listing: {offending}"),
            ));
        }
        if let Some(rest) = line.strip_prefix(&format!("tables of {schema}: ")) {
            let table = rest.split_once("; ")?.1.split_once(" has ")?.0;
            let details = self.details_of(table)?;
            let names: Vec<&str> = objects.tables.iter().map(|t| t.name.as_str()).collect();
            let actual = format!(
                "tables of {schema}: {}; {table} has {}, {} and {}",
                names.join(", "),
                count_of(details.columns.len(), "column"),
                count_of(details.keys.len(), "key"),
                count_of(details.foreign_keys.len(), "foreign key"),
            );
            return Some(Check::equals(line, &actual));
        }
        if let Some(rest) = line.strip_prefix("expanding table `") {
            let table = rest.split_once('`')?.0;
            let details = self.details_of(table)?;
            let actual = format!(
                "expanding table `{table}` loads its {}, {} and {}",
                count_of(details.columns.len(), "column"),
                count_of(details.keys.len(), "key"),
                count_of(details.indexes.len(), "index"),
            );
            return Some(Check::equals(line, &actual));
        }
        None
    }
}

/// Tables the user expands: those in `expand`, and those whose details a report line
/// describes ("...; t2 has 2 columns...").
fn tables_to_expand(expand: &[&str], case: &Case, schema: &str) -> Result<Vec<String>, OpError> {
    let mut tables = match expand {
        [] => Vec::new(),
        ["tables", table] => vec![(*table).to_owned()],
        other => {
            return Err(OpError::Pending(format!(
                "expanding {other:?} is not implemented yet"
            )));
        }
    };
    let prefix = format!("tables of {schema}: ");
    for line in &case.expect.report {
        let described = line
            .strip_prefix(&prefix)
            .and_then(|rest| rest.split_once("; "))
            .and_then(|(_, rest)| rest.split_once(" has "))
            .map(|(table, _)| table.to_owned());
        tables.extend(described);
    }
    Ok(tables)
}

fn reads_details(sql: &str) -> bool {
    DETAIL_CATALOGS.iter().any(|catalog| sql.contains(catalog))
}

/// The explorer's view of a schema in the words of the EXP-001 report line.
fn describe_schema(objects: &SchemaObjects) -> String {
    let tables: Vec<String> = objects
        .tables
        .iter()
        .map(|t| match t.partitions.as_slice() {
            [] if t.partitioned => format!("{} (partitioned)", t.name),
            [] => t.name.clone(),
            [single] => format!("{} (partitioned, with {single})", t.name),
            [rest @ .., last] => format!(
                "{} (partitioned, with {} and {last})",
                t.name,
                rest.join(", ")
            ),
        })
        .collect();
    let routines: Vec<&str> = objects.routines.iter().map(|r| r.name.as_str()).collect();
    format!(
        "tables: {}; views: {}; routines: {}",
        tables.join(", "),
        objects.views.join(", "),
        routines.join(", ")
    )
}

/// Milliseconds to list a schema of 10 000 tables in a fresh explorer.
async fn measure_ten_k_listing(env: &Env) -> Result<f64, OpError> {
    fixtures::create_ten_k_schema(&env.native).await?;
    let measured = async {
        let mut explorer = Explorer::new(open_session(env, None).await?);
        let started = Instant::now();
        let count = explorer.schema(fixtures::TEN_K_SCHEMA).await?.tables.len();
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        if count != 10_000 {
            return Err(OpError::Failed(anyhow::anyhow!(
                "listed {count} tables instead of 10000"
            )));
        }
        Ok(elapsed)
    }
    .await;
    fixtures::drop_ten_k_schema(&env.native).await?;
    measured
}
