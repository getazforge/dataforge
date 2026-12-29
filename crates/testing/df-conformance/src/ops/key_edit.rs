//! `key_edit`: open a hash in the key viewer and save another value of one of its fields.

use anyhow::{Context, bail};
use df_core::KeyBrowser;
use df_driver_api::{HashFieldEdit, KeyContent};

use super::{OpOutcome, OpResult, Params, open_session};
use crate::env::Env;

pub async fn run(env: &Env, params: &Params<'_>) -> OpResult {
    params.only(&["key", "field", "value"])?;
    let (key, field) = (params.str("key")?.as_bytes(), params.str("field")?);
    let database = env.default_profile().config.database;
    let mut keys = KeyBrowser::new(open_session(env, None).await?);
    let old = shown_value(&mut keys, &database, key, field).await?;
    let edit = HashFieldEdit {
        field: field.into(),
        old,
        new: params.str("value")?.into(),
    };
    let saved = keys.edit_field(&database, key, &edit).await;
    Ok(OpOutcome {
        sent: keys.take_sent(),
        error: saved.err().map(|err| err.to_string()),
        ..OpOutcome::default()
    })
}

/// The field's value as the viewer has it.
async fn shown_value(
    keys: &mut KeyBrowser,
    database: &str,
    key: &[u8],
    field: &str,
) -> anyhow::Result<Vec<u8>> {
    let KeyContent::Hash(fields) = keys.open(database, key).await?.content else {
        bail!("the key is not a hash");
    };
    let found = fields
        .into_iter()
        .find(|(name, _)| name == field.as_bytes());
    let (_, value) = found.with_context(|| format!("the hash has no field `{field}`"))?;
    Ok(value)
}
