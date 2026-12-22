//! The connection form and its URL: `connection_form` edits a form, while
//! `data_source_from_url` and `explorer_paste` propose a data source. None of them
//! touches a server.

use df_core::connection_form::{
    ConnectionFields, ConnectionForm, DataSourceDraft, UrlEngine, UrlError, draft_from_clipboard,
};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;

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
                    fields.engine.engine(),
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

fn address(fields: &ConnectionFields) -> String {
    format!(
        "host = {}, port = {}, database = {}",
        fields.host, fields.port, fields.database
    )
}

fn described(fields: &ConnectionFields) -> String {
    format!("engine = {}, {}", fields.engine.engine(), address(fields))
}
