//! `layout_roundtrip`: save the docks as a named layout, change them, restore the layout
//! and delete it, reading the file back with a new store each time, as the next start of
//! the app would.

use std::io;
use std::path::Path;

use anyhow::anyhow;
use df_core::LayoutStore;
use df_core::workspace::{SavedDock, SavedDocks};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;
use crate::env::Env;

/// The docks to start from: the explorer open, at a width that is not the app's own.
const DOCKS: SavedDocks = SavedDocks {
    left: SavedDock {
        size: 417.,
        open: true,
    },
    bottom: SavedDock {
        size: 233.,
        open: true,
    },
};

pub fn run(env: &Env, case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["name", "change"])?;
    let name = params.str("name")?;
    let changed = apply(params.str("change")?)?;

    let folder = env
        .work_dir
        .join(format!("layout-roundtrip-{}", std::process::id()));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    let store = || LayoutStore::new(&folder);

    store().save_new(name, DOCKS)?;
    let saved = store().list()?;
    let saved_file = stored(&folder)?;

    let restored = store().restore(name)?;
    let restored_file = stored(&folder)?;

    store().delete(name)?;
    let deleted = store().list()?;
    let deleted_file = stored(&folder)?;
    std::fs::remove_dir_all(&folder)?;

    // A name as the file writes it.
    let written = format!("{name:?}");
    let report = report_checks(case, |report| match report {
        "after save the layout is listed and marked current" => Some(Check::new(
            saved
                .iter()
                .any(|layout| layout.name == name && layout.current)
                && saved_file.contains(&written),
            format!("listed: {saved:?}; stored: {saved_file}"),
        )),
        "after hiding the explorer and choosing Restore, the explorer is visible with its previous width" => {
            Some(Check::new(
                !changed.left.open && restored.left == DOCKS.left && restored_file == saved_file,
                format!("changed to {changed:?}, restored: {restored:?}"),
            ))
        }
        "after Delete the layout is no longer listed nor stored" => Some(Check::new(
            deleted.iter().all(|layout| layout.name != name) && !deleted_file.contains(&written),
            format!("listed: {deleted:?}; stored: {deleted_file}"),
        )),
        _ => None,
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

/// The docks after what the user did to them.
fn apply(change: &str) -> Result<SavedDocks, OpError> {
    let mut docks = DOCKS;
    match change {
        "hide_explorer" => docks.left.open = false,
        other => return Err(OpError::Failed(anyhow!("unknown `change`: `{other}`"))),
    }
    Ok(docks)
}

/// The layouts file as it is on disk.
fn stored(folder: &Path) -> io::Result<String> {
    std::fs::read_to_string(folder.join("layouts.json"))
}
