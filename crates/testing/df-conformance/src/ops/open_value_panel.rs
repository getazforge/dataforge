//! `open_value_panel`: open one large cell, look at what the panel holds, scroll once.

use std::time::Instant;

use anyhow::anyhow;
use df_core::ValuePanel;
use df_core::grid::RowId;
use df_core::value_panel::{CHUNK_SIZE, Content};
use df_sql::quote;

use super::{
    Check, OpError, OpOutcome, OpResult, Params, open_session, report_checks, split_table,
};
use crate::case::Case;
use crate::env::Env;

pub async fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["table", "key", "column"])?;
    let (schema, table) = split_table(params.str("table")?)?;
    let column = params.str("column")?;
    let key = params
        .values("key")?
        .into_iter()
        .map(|(name, value)| match value {
            Some(value) => Ok((name, value)),
            None => Err(anyhow!("key column `{name}` is null")),
        })
        .collect::<Result<Vec<_>, _>>()?;

    let session = open_session(env, None).await?;
    let mut panel = ValuePanel::open(
        session,
        env.default_profile().config.engine,
        schema,
        table,
        RowId(key.clone()),
        column,
    )
    .await?;
    let size = panel.size_label();
    let opened = binary(&panel)?.to_vec();
    let more = panel.has_more();
    // What the UI thread does with a chunk that arrived: build what it shows.
    let first_view_ms = time_hex_view(&panel, 0);
    panel.load_more().await?;
    let scrolled = binary(&panel)?.to_vec();
    let next_view_ms = time_hex_view(&panel, opened.len());

    // The same bytes, read by the native client.
    let filter: Vec<String> = key
        .iter()
        .map(|(c, v)| format!("{} = {}", quote::ident(c), quote::literal(v)))
        .collect();
    let native = |offset: u64| {
        format!(
            "select encode(substring({} from {} for {CHUNK_SIZE}), 'hex') from {} where {}",
            quote::ident(column),
            offset + 1,
            quote::qualified(schema, table),
            filter.join(" and ")
        )
    };
    let first = env.native.value(&native(0)).await?;
    let second = env.native.value(&native(CHUNK_SIZE)).await?;

    let first_matches = hex(&opened) == first;
    let next_matches = scrolled
        .split_at_checked(opened.len())
        .is_some_and(|(held, next)| held == opened && hex(next) == second);
    let report = report_checks(case, |line| {
        (line == "size is shown as 1 MiB; the first 64 KiB are displayed; the rest loads on scroll")
            .then(|| {
                Check::new(
                    size == "1 MiB"
                        && opened.len() as u64 == CHUNK_SIZE
                        && first_matches
                        && more
                        && next_matches,
                    format!(
                        "size {size}; {} bytes held on opening, equal to the server's: \
                         {first_matches}; {} after one scroll, next chunk equal: {next_matches}",
                        opened.len(),
                        scrolled.len()
                    ),
                )
            })
    });
    let mut outcome = OpOutcome {
        sent: panel.take_sent(),
        report,
        ..OpOutcome::default()
    };
    outcome
        .measured
        .insert("initial_bytes_max".into(), opened.len() as f64);
    outcome
        .measured
        .insert("ui_block_ms_max".into(), first_view_ms.max(next_view_ms));
    Ok(outcome)
}

fn binary(panel: &ValuePanel) -> Result<&[u8], OpError> {
    match panel.content() {
        Content::Binary(bytes) => Ok(bytes),
        _ => Err(OpError::Pending(
            "the value panel case for a non-binary cell is not implemented yet".to_owned(),
        )),
    }
}

fn time_hex_view(panel: &ValuePanel, offset: usize) -> f64 {
    let started = Instant::now();
    std::hint::black_box(panel.hex_view(offset));
    started.elapsed().as_secs_f64() * 1000.0
}

/// As PostgreSQL's `encode(.., 'hex')` writes bytes.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
