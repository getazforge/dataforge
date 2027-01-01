//! The connection form and its URL: `connection_form` edits a form, while
//! `data_source_from_url`, `data_source_from_file`, `explorer_paste` and
//! `data_source_copy_paste` propose a data source. None of them touches a server.

mod sandbox;

use anyhow::Context;
use df_core::connection_form::{
    ConnectionFields, ConnectionForm, DataSourceDraft, UrlEngine, UrlError, copy_data_source,
    draft_from_clipboard, draft_from_file,
};
use df_driver_api::Engine;
use forge_secrets::SecretStore;
use sandbox::Sandbox;

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

pub fn form(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["engine", "steps"])?;
    let engine = match params.str("engine")? {
        "postgres" => UrlEngine::Postgres,
        "mysql" => UrlEngine::MySql,
        "mariadb" => UrlEngine::MariaDb,
        other => {
            return Err(OpError::Pending(format!(
                "a `{other}` connection form is not implemented yet"
            )));
        }
    };
    let mut form = ConnectionForm::new(engine);
    let mut outcome = OpOutcome::default();
    // The URL box and the fields as each step left them.
    let mut after = Vec::new();
    for step in params.list("steps")? {
        step.only(&["set", "set_url"])?;
        if step.has("set") {
            set_fields(&mut form, &step.mapping("set")?)?;
        } else if let Err(err) = form.set_url(step.str("set_url")?) {
            outcome.error = Some(err.to_string());
        }
        after.push((form.url().to_owned(), form.fields().clone()));
    }
    outcome.report = report_checks(case, |line| match line {
        "after step 1 the URL ends with //127.0.0.1:55432/shop" => {
            let (url, _) = after.first()?;
            Some(Check::new(
                url.starts_with("postgres:") && url.ends_with("//127.0.0.1:55432/shop"),
                format!("app reports: {url}"),
            ))
        }
        "after step 2 host = db.example.test, port = 6543, database = other" => {
            let (_, fields) = after.get(1)?;
            Some(Check::equals(
                line,
                &format!("after step 2 {}", address(fields)),
            ))
        }
        _ => None,
    });
    Ok(outcome)
}

fn set_fields(form: &mut ConnectionForm, set: &Params<'_>) -> Result<(), OpError> {
    set.only(&["host", "port", "database"])?;
    if let Some(host) = set.opt_str("host")? {
        form.set_host(host);
    }
    if set.has("port") {
        form.set_port(u16::try_from(set.u64("port")?)?);
    }
    if let Some(database) = set.opt_str("database")? {
        form.set_database(database);
    }
    Ok(())
}

pub fn from_url(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["url"])?;
    // The type says the draft comes from the URL alone: it is handed no secret store
    // and no directory to write to.
    let propose: fn(&str) -> Result<DataSourceDraft, UrlError> = DataSourceDraft::from_url;
    let draft = propose(params.str("url")?)?;
    // Naming every member keeps this from compiling if the draft gains a password.
    let DataSourceDraft {
        name,
        fields,
        read_only: _,
        ssl_mode: _,
        ssh: _,
        properties: _,
    } = &draft;
    let ConnectionFields { user, .. } = fields;

    let report = report_checks(case, |line| match line {
        "engine = PostgreSQL, host = 127.0.0.1, port = 55432, database = shop" => {
            Some(Check::equals(line, &described(fields)))
        }
        "default name is shop@127.0.0.1" => {
            Some(Check::equals(line, &format!("default name is {name}")))
        }
        "user and password are empty; nothing is stored until the dialog is confirmed" => Some(
            Check::new(user.is_none(), format!("app reports: {draft:?}")),
        ),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

pub fn from_file(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["path"])?;
    let requested = params.str("path")?;
    let name = requested
        .strip_prefix("<sandbox>/")
        .with_context(|| format!("`{requested}` is not a file in <sandbox>"))?;
    let sandbox = Sandbox::new()?;
    let database = sandbox.sqlite_database(name)?;
    let text = sandbox.file("notes.sqlite", b"a text file, not a database\n")?;
    let offered = draft_from_file(&database, &[])?;
    let refused = draft_from_file(&text, &[])?;

    let report = report_checks(case, |line| match line {
        "engine detected as SQLite, path prefilled" => {
            let detected = offered.as_ref().is_some_and(|draft| {
                draft.fields.engine == Engine::Sqlite
                    && Some(draft.fields.path.as_str()) == database.to_str()
            });
            Some(Check::new(
                detected && refused.is_none(),
                format!("app offers: {offered:?}; for a text file: {refused:?}"),
            ))
        }
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

pub fn paste(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["clipboard"])?;
    let clipboard = params.str("clipboard")?;
    let offered = draft_from_clipboard(clipboard, &[]);

    let report = report_checks(case, |line| match line {
        "the same dialog as 'from URL' opens with engine MySQL, host 127.0.0.1, port 53306, database shop" =>
        {
            let same = offered == DataSourceDraft::from_url(clipboard).ok();
            let shown = offered.as_ref().map(|DataSourceDraft { fields, .. }| {
                format!(
                    "the same dialog as 'from URL' opens with engine {}, host {}, port {}, database {}",
                    fields.engine,
                    fields.host,
                    fields.port,
                    fields.database
                )
            });
            Some(Check::new(
                same && shown.as_deref() == Some(line),
                format!("app offers: {offered:?}"),
            ))
        }
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

pub fn copy_paste(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["source"])?;
    let profile = env.profile(params.str("source")?)?;
    let config = &profile.config;
    let reference = profile
        .password
        .as_ref()
        .context("the data source has no password to leave out")?;
    let password = env
        .secrets
        .get(reference)?
        .context("the data source's password is not in the store")?;
    let user = config
        .user
        .as_deref()
        .context("the data source has no user")?;

    let text = copy_data_source(&profile).context("the data source cannot be copied")?;
    let pasted = draft_from_clipboard(&text, &[&config.name]);
    // Spelled out here rather than asked of the model under test.
    let url = format!(
        "postgres://{user}@{}:{}/{}",
        config.host, config.port, config.database
    );

    let report = report_checks(case, |line| match line {
        "clipboard text contains engine, URL and user name and does not contain the password" => {
            let holds = [&config.engine.to_string(), &url, user]
                .iter()
                .all(|part| text.contains(*part));
            let leaks = text.contains(password.as_str());
            // A leaking text is not echoed into the report.
            let shown = if leaks {
                "the password is in the clipboard text".to_owned()
            } else {
                format!("clipboard holds: {text:?}")
            };
            Some(Check::new(holds && !leaks, shown))
        }
        "paste opens a new data source named `pg-a [2]` with the password empty" => {
            // Naming every member keeps this from compiling if the draft gains a
            // password.
            let ok = pasted.as_ref().is_some_and(|draft| {
                let DataSourceDraft {
                    name,
                    fields,
                    read_only,
                    ssl_mode,
                    ssh,
                    properties,
                } = draft;
                name == "pg-a [2]"
                    && fields.user.as_deref() == Some(user)
                    && *read_only == config.read_only
                    && *ssl_mode == config.ssl_mode
                    && ssh.as_ref() == profile.ssh.as_ref().map(|ssh| &ssh.server)
                    && *properties == config.properties
                    && !format!("{draft:?}").contains(password.as_str())
            });
            let shown = pasted.as_ref().map(|draft| &draft.name);
            Some(Check::new(ok, format!("app opens: {shown:?}")))
        }
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

fn address(fields: &ConnectionFields) -> String {
    format!(
        "host = {}, port = {}, database = {}",
        fields.host, fields.port, fields.database
    )
}

fn described(fields: &ConnectionFields) -> String {
    format!("engine = {}, {}", fields.engine, address(fields))
}
