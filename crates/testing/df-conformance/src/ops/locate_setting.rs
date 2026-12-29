//! `locate_setting`: where the app offers a setting, as the core's settings table says.

use anyhow::anyhow;
use df_core::settings::{RESULTS_TOOLBAR, settings};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;

pub fn run(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["setting"])?;
    let key = params.str("setting")?;
    let setting = settings()
        .iter()
        .find(|setting| setting.key == key)
        .ok_or_else(|| OpError::Failed(anyhow!("there is no setting `{key}`")))?;

    let report = report_checks(case, |line| {
        line.contains("next to the results").then(|| {
            let found = !setting.page.is_empty() && setting.also_in.contains(&RESULTS_TOOLBAR);
            let detail = format!(
                "app reports: `{}` on settings page {}, also in: {}",
                setting.label,
                setting.page,
                setting.also_in.join(", ")
            );
            Check::new(found, detail)
        })
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}
