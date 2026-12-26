//! `close_project`: save the open projects, close the last of them and see what the
//! core's rule says follows.

use anyhow::anyhow;
use df_core::{AfterClose, WorkspaceStore, after_close};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

pub fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["open_projects"])?;
    let open = usize::try_from(params.u64("open_projects")?)?;
    if open == 0 {
        return Err(OpError::Failed(anyhow!("there is no project to close")));
    }

    let folder = env
        .work_dir
        .join(format!("close-project-{}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    let store = WorkspaceStore::new(&folder);
    let mut saved: Vec<String> = (1..=open).map(|n| format!("project-{n}")).collect();
    for project in &saved {
        store.save(project, &[])?;
    }
    let after = after_close(open, store.recent_projects()?);
    std::fs::remove_dir_all(&folder)?;

    saved.sort();
    let report = report_checks(case, |report| match report {
        "the application stays open on a start window listing recent workspaces" => {
            let listed = match &after {
                AfterClose::StartWindow { recent } => {
                    let mut names: Vec<&str> = recent.iter().map(|p| p.name.as_str()).collect();
                    names.sort_unstable();
                    names == saved
                }
                AfterClose::OtherProjects => false,
            };
            Some(Check::new(listed, format!("after closing: {after:?}")))
        }
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}
