//! `ddl_source_introspect`, `apply_ddl` and `delete_ddl_source`: a data source built
//! from SQL files, what applying it to a schema would run, and what deleting it leaves.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use df_core::connection_form::DataSourceEditor;
use df_core::{ConnectionProfile, DdlMapping, DdlSource, Explorer, TxState};
use df_driver_api::{Engine, TableDetails};
use forge_secrets::MemoryStore;

use super::{Check, OpError, OpOutcome, OpResult, Params, count_of, open_session, report_checks};
use crate::case::Case;
use crate::env::Env;

/// The schema an unqualified name of the files is in.
const FILES_SCHEMA: &str = "public";

/// A folder of one operation, gone when it is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn create(work_dir: &Path, op: &str) -> std::io::Result<Self> {
        let folder = work_dir.join(format!("{op}-{}", std::process::id()));
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }

    /// The files of a DDL data source, one for each of `scripts`.
    fn source(&self, scripts: &[&str]) -> std::io::Result<DdlSource> {
        let mut source = DdlSource::default();
        for (i, script) in scripts.iter().enumerate() {
            let path = self.0.join(format!("{}.sql", i + 1));
            fs::write(&path, script)?;
            source.files.push(path);
        }
        Ok(source)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // What is left is only the run's own files.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The data source the app saves for `source`.
fn profile_of(env: &Env, source: DdlSource) -> ConnectionProfile {
    let mut profile = env.default_profile();
    "ddl".clone_into(&mut profile.config.name);
    profile.config.host = String::new();
    profile.config.port = 0;
    profile.config.database = String::new();
    profile.config.user = None;
    profile.password = None;
    profile.ddl = Some(source);
    profile
}

pub async fn introspect(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["dialect", "files"])?;
    if params.str("dialect")? != "postgres" {
        return Err(OpError::Pending(
            "only PostgreSQL files are read".to_owned(),
        ));
    }
    let scripts = params.strings("files")?;
    let scratch = Scratch::create(&env.work_dir, "ddl_source_introspect")?;
    let source = scratch.source(&scripts)?;
    let catalog = source.load(FILES_SCHEMA)?;
    let profile = profile_of(env, source);
    // No password store holds anything, and the profile names no server.
    let session = df_core::open_session(&profile, &MemoryStore::default()).await?;
    let mut explorer = Explorer::new(session);
    let tables = tables_of(&mut explorer, FILES_SCHEMA).await?;
    let sent = explorer.take_sent();

    let described: Vec<String> = tables
        .iter()
        .map(|(name, details)| {
            let mut parts = vec![
                count_of(details.columns.len(), "column"),
                count_of(details.keys.len(), "key"),
            ];
            if !details.foreign_keys.is_empty() {
                parts.push(count_of(details.foreign_keys.len(), "foreign key"));
            }
            format!("{name} ({})", parts.join(", "))
        })
        .collect();
    let sequences = catalog
        .schemas
        .get(FILES_SCHEMA)
        .map_or(0, |schema| schema.sequences.len());
    let summary = format!("tables: {}; sequences: {sequences}", described.join(", "));
    let reference = reference_tables(env, case, &scripts).await?;
    let same = tables == reference;

    let report = report_checks(case, |line| match line {
        "no connection is opened to build the model" => Some(Check::new(
            sent.is_empty() && catalog.not_loaded.is_empty(),
            format!("sent: {sent:?}; not read: {:?}", catalog.not_loaded),
        )),
        line if line.starts_with("tables: ") => Some(Check::new(
            line == summary && same,
            format!(
                "app reports: {summary}; the same as the server builds from the files: {same} \
                 (files: {tables:?}; server: {reference:?})"
            ),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        sent,
        report,
        ..OpOutcome::default()
    })
}

/// The tables of `schema` as the explorer expands them.
async fn tables_of(
    explorer: &mut Explorer,
    schema: &str,
) -> Result<Vec<(String, TableDetails)>, OpError> {
    let names: Vec<String> = explorer
        .schema(schema)
        .await?
        .tables
        .iter()
        .map(|table| table.name.clone())
        .collect();
    let mut tables = Vec::new();
    for name in names {
        let details = explorer.table(schema, &name).await?.clone();
        tables.push((name, details));
    }
    Ok(tables)
}

/// The reference the model is held against: the server runs the files in the schema the
/// case sets up, and its explorer expands the same tables. The app has no part in it.
async fn reference_tables(
    env: &Env,
    case: &Case,
    scripts: &[&str],
) -> Result<Vec<(String, TableDetails)>, OpError> {
    let schema = case
        .setup
        .iter()
        .find_map(|step| step.strip_prefix("create schema "))
        .context("the case sets up no schema for the server to run the files in")?;
    for script in scripts {
        env.native
            .batch(&format!(
                "set search_path to {schema}; {script} reset search_path"
            ))
            .await?;
    }
    let mut explorer = Explorer::new(open_session(env, None).await?);
    let mut tables = tables_of(&mut explorer, schema).await?;
    for (_, details) in &mut tables {
        for key in &mut details.foreign_keys {
            if key.referenced_schema == schema {
                FILES_SCHEMA.clone_into(&mut key.referenced_schema);
            }
        }
        // A file has no rows to address.
        details.row_locator = None;
    }
    Ok(tables)
}

pub async fn apply(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["source_files", "target_schema", "preview_only"])?;
    if !params.bool("preview_only", false)? {
        return Err(OpError::Pending(
            "only the preview of applying DDL files is checked".to_owned(),
        ));
    }
    let schema = params.str("target_schema")?;
    let scratch = Scratch::create(&env.work_dir, "apply_ddl")?;
    let source = scratch.source(&params.strings("source_files")?)?;
    let mut session = open_session(env, None).await?;
    // The session was just opened: nothing is open on it.
    let comparison = df_core::compare_ddl(
        &source,
        Engine::Postgres,
        session.as_mut(),
        TxState::Idle,
        schema,
    )
    .await?;
    // The widest preview: what is destructive included.
    let preview = comparison.statements(true);
    let extension_functions: usize = env
        .native
        .value(&format!(
            "select count(*) from pg_proc p join pg_depend d on d.objid = p.oid and d.deptype = 'e' \
             join pg_extension e on e.oid = d.refobjid \
             where e.extname = 'pgcrypto' and p.pronamespace = '{}'::regnamespace",
            schema.replace('\'', "''")
        ))
        .await?
        .parse()
        .context("the number of extension functions")?;
    let listed = comparison
        .not_compared
        .iter()
        .filter(|left| left.object.starts_with("function ") && !left.reason.is_empty())
        .count();
    let drops: Vec<&String> = preview
        .iter()
        .filter(|statement| statement.starts_with("drop "))
        .collect();

    let report = report_checks(case, |line| match line {
        "the preview contains no DROP for the functions of extension pgcrypto" => Some(Check::new(
            extension_functions > 0 && !preview.is_empty() && drops.is_empty(),
            format!("{extension_functions} extension functions; preview: {preview:?}"),
        )),
        "objects that could not be compared are listed as 'not compared', with the reason" => {
            Some(Check::new(
                extension_functions > 0 && listed >= extension_functions,
                format!(
                    "{listed} functions of {} objects not compared: {:?}",
                    comparison.not_compared.len(),
                    comparison.not_compared
                ),
            ))
        }
        _ => None,
    });
    Ok(OpOutcome {
        sent: preview,
        report,
        ..OpOutcome::default()
    })
}

pub fn delete(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["mapped_to"])?;
    let target = params.str("mapped_to")?;
    let scratch = Scratch::create(&env.work_dir, "delete_ddl_source")?;
    let store = ProfileStore::new(&scratch.0, Arc::new(MemoryStore::default()));
    let save = |profile| {
        store.save(
            &SavedProfile {
                profile,
                storage: PasswordStorage::Never,
                ai_access: Default::default(),
            },
            None,
        )
    };
    let mut live = env.profile(target)?;
    live.password = None;
    save(live)?;
    let mut source = scratch.source(&["create table t (id int primary key);"])?;
    source.mappings.push(DdlMapping {
        data_source: target.to_owned(),
        schema: FILES_SCHEMA.to_owned(),
    });
    save(profile_of(env, source))?;

    let mut editor = DataSourceEditor::load(&store)?;
    let id = editor
        .sources()
        .find_map(|(id, saved)| saved.profile.ddl.is_some().then_some(id))
        .context("the DDL data source was not saved")?;
    let confirmation = editor.removal_confirmation(id);
    editor.delete(id)?;
    editor.apply(&store)?;
    let left = store.load_all()?;
    let names: Vec<&str> = left
        .iter()
        .map(|saved| saved.profile.config.name.as_str())
        .collect();
    let dangling = left
        .iter()
        .filter_map(|saved| saved.profile.ddl.as_ref())
        .flat_map(|ddl| &ddl.mappings)
        .filter(|mapping| !names.contains(&mapping.data_source.as_str()))
        .count();

    let report = report_checks(case, |line| {
        (line
            == "the delete confirmation names the mapping, and after deletion no mapping refers \
                to a missing source")
            .then(|| {
                Check::new(
                    confirmation.as_ref().is_some_and(|c| c.contains(target))
                        && names == [target]
                        && dangling == 0,
                    format!(
                        "confirmation: {confirmation:?}; left: {names:?}; dangling: {dangling}"
                    ),
                )
            })
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}
