//! `generate_ddl`: generate the script of a table or schema, and run it where the case
//! says: in another schema, or on a new empty database.

use anyhow::{Result, anyhow};
use df_core::{ConnectionProfile, QueryTab, ScriptMode, ScriptRun, TxMode};
use df_driver_api::Engine;
use df_sql::quote;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, first_error, open_query_tab, open_session,
    report_checks, split_table,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["object", "scope", "run_in_schema"])?;
    match params.opt_str("scope")? {
        None | Some("table") => table(env, case, params).await,
        Some("schema") if !params.has("run_in_schema") => schema(env, case, params).await,
        Some(other) => Err(OpError::Pending(format!(
            "`scope: {other}` with these parameters is not implemented yet"
        ))),
    }
}

async fn table(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    let (schema, table) = split_table(params.str("object")?)?;
    let target = params.opt_str("run_in_schema")?.unwrap_or(schema);
    let mut session = open_session(env, None).await?;
    let script =
        df_core::table_ddl(Engine::Postgres, session.as_mut(), schema, table, target).await?;
    let mut sent = session.take_sent();

    let mut error = None;
    if params.has("run_in_schema") {
        let mut tab = open_query_tab(env, TxMode::Auto, false).await?;
        let run = tab.run_script(&script, ScriptMode::SingleTransaction).await;
        error = first_error(&run);
        sent.extend(tab.take_sent());
    }

    let report = report_checks(case, |line| {
        (line == "the script contains create table, the primary key and the self-referencing foreign key")
            .then(|| table_contents(&script, &quote::qualified(target, table)))
    });
    Ok(OpOutcome {
        sent,
        error,
        report,
        ..OpOutcome::default()
    })
}

fn table_contents(script: &str, name: &str) -> Check {
    let expected = [
        format!("create table {name} ("),
        "PRIMARY KEY (id)".to_owned(),
        format!("FOREIGN KEY (parent_id) REFERENCES {name}(id)"),
    ];
    Check::new(
        expected.iter().all(|part| script.contains(part)),
        format!("script:\n{script}"),
    )
}

async fn schema(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    let schema = params.str("object")?;
    let mut session = open_session(env, None).await?;
    let script = df_core::schema_ddl(Engine::Postgres, session.as_mut(), schema).await?;
    let mut sent = session.take_sent();

    let database = format!("cf_ddl_{}", std::process::id());
    let drop = format!("drop database if exists {database} with (force)");
    env.native.batch(&drop).await?;
    env.native
        .batch(&format!("create database {database} template template0"))
        .await?;
    let run = run_on(env, &database, &script).await;
    env.native.batch(&drop).await?;
    let (run, run_sent) = run?;
    sent.extend(run_sent);

    let expected = expected(env, schema).await?;
    let report = report_checks(case, |line| {
        if let Some(rest) = line.strip_prefix("the script creates ") {
            let (tables, _) = rest.split_once("), ")?;
            let (_, tables) = tables.split_once(" tables (")?;
            let tables: Vec<&str> = tables.split(", ").collect();
            return Some(schema_contents(&script, schema, &tables, &expected));
        }
        (line == "run on an empty database it finishes without error").then(|| {
            Check::new(
                !run.statements.is_empty() && run.first_error().is_none() && run.not_run == 0,
                format!("first error: {:?}", first_error(&run)),
            )
        })
    });
    Ok(OpOutcome {
        sent,
        error: first_error(&run),
        report,
        ..OpOutcome::default()
    })
}

async fn run_on(env: &Env, database: &str, script: &str) -> Result<(ScriptRun, Vec<String>)> {
    let mut profile: ConnectionProfile = env.default_profile();
    profile.config.database = database.to_owned();
    let session = df_core::open_session(&profile, env.secrets.as_ref()).await?;
    let mut tab = QueryTab::new(session, &profile.config, TxMode::Auto);
    let run = tab.run_script(script, ScriptMode::SingleTransaction).await;
    Ok((run, tab.take_sent()))
}

/// What the script has to hold, read by the native client.
struct Expected {
    /// Names of the key constraints and indexes.
    keys_and_indexes: Vec<String>,
    /// Pairs of objects, the first of which the script has to create before the second:
    /// a referenced table before its referrer, a type before a table with such a column.
    order: Vec<(String, String)>,
}

async fn expected(env: &Env, schema: &str) -> Result<Expected> {
    let schema = quote::literal(schema);
    let names = format!(
        "select conname from pg_constraint c join pg_namespace n on n.oid = c.connamespace \
         where n.nspname = {schema} and c.contype in ('p', 'u', 'f') \
         union select indexname from pg_indexes where schemaname = {schema}"
    );
    let order = format!(
        "select case t.typtype when 'd' then 'domain ' else 'type ' end \
           || format('%I.%I', n.nspname, t.typname), format('table %I.%I', n.nspname, c.relname) \
         from pg_attribute a join pg_class c on c.oid = a.attrelid and c.relkind = 'r' \
         join pg_type t on t.oid = a.atttypid join pg_namespace n on n.oid = c.relnamespace \
         where t.typnamespace = n.oid and n.nspname = {schema} \
         union select format('table %I.%I', n.nspname, r.relname), \
           format('table %I.%I', n.nspname, c.relname) \
         from pg_constraint k join pg_class c on c.oid = k.conrelid \
         join pg_class r on r.oid = k.confrelid join pg_namespace n on n.oid = c.relnamespace \
         where k.contype = 'f' and r.oid <> c.oid and r.relnamespace = n.oid \
           and n.nspname = {schema}"
    );
    let text = |row: Vec<Option<String>>| row.into_iter().flatten().collect::<Vec<_>>();
    let mut expected = Expected {
        keys_and_indexes: Vec::new(),
        order: Vec::new(),
    };
    for row in env.native.rows(&names).await? {
        expected.keys_and_indexes.extend(text(row));
    }
    for row in env.native.rows(&order).await? {
        let [first, then] = <[String; 2]>::try_from(text(row))
            .map_err(|row| anyhow!("expected two names, got {row:?}"))?;
        expected.order.push((first, then));
    }
    Ok(expected)
}

/// Exactly the named tables, every key and index, and everything before what uses it.
fn schema_contents(script: &str, schema: &str, tables: &[&str], expected: &Expected) -> Check {
    let statements = df_sql::split(script);
    let created = |object: &str| {
        let prefix = format!("create {object} ");
        statements.iter().position(|s| s.text.starts_with(&prefix))
    };
    let count = statements
        .iter()
        .filter(|s| s.text.starts_with("create table "))
        .count();
    let all_tables = tables
        .iter()
        .all(|name| created(&format!("table {}", quote::qualified(schema, name))).is_some());
    let missing: Vec<&String> = expected
        .keys_and_indexes
        .iter()
        .filter(|name| !script.contains(quote::ident(name).as_ref()))
        .collect();
    let misplaced: Vec<&(String, String)> = expected
        .order
        .iter()
        .filter(
            |(first, then)| !matches!((created(first), created(then)), (Some(a), Some(b)) if a < b),
        )
        .collect();
    Check::new(
        count == tables.len()
            && all_tables
            && !expected.keys_and_indexes.is_empty()
            && missing.is_empty()
            && !expected.order.is_empty()
            && misplaced.is_empty(),
        format!("{count} tables, missing {missing:?}, misplaced {misplaced:?}, script:\n{script}"),
    )
}
