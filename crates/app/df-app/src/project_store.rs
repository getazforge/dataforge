//! Where the views of the open project keep how they were left, such as a table's
//! columns.

use std::path::PathBuf;
use std::sync::Arc;

use df_core::workspace::{WorkspaceError, WorkspaceStore};
use gpui_kit::*;

use crate::notifications::{Level, Notice, notify};

/// The saved state of one project.
#[derive(Clone)]
pub struct ProjectStore {
    store: Arc<WorkspaceStore>,
    project: SharedString,
}

/// `None` where nothing is saved, as without a configuration folder.
struct Open(Option<ProjectStore>);

impl Global for Open {}

/// Takes the store of the project the window shows from now on.
pub fn open(config_dir: Option<PathBuf>, project: &str, cx: &mut App) {
    let store = config_dir.map(|directory| ProjectStore {
        store: Arc::new(WorkspaceStore::new(directory)),
        project: project.to_owned().into(),
    });
    cx.set_global(Open(store));
}

/// Whether the open project has a place to keep anything.
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Open>().is_some_and(|open| open.0.is_some())
}

/// What `read` finds in the open project's state; the default where nothing is saved or
/// the file cannot be read, which the project says when it opens.
pub fn read<T: Default>(
    cx: &App,
    read: impl FnOnce(&WorkspaceStore, &str) -> Result<T, WorkspaceError>,
) -> T {
    cx.try_global::<Open>()
        .and_then(|open| open.0.as_ref())
        .and_then(|open| read(&open.store, &open.project).ok())
        .unwrap_or_default()
}

/// Changes the open project's state, and tells the user if it cannot be saved.
pub fn write(
    cx: &mut App,
    change: impl FnOnce(&WorkspaceStore, &str) -> Result<(), WorkspaceError>,
) {
    write_or_tell("View not saved", cx, change);
}

/// [`write`], telling a failure under `title`.
pub fn write_or_tell(
    title: &'static str,
    cx: &mut App,
    write: impl FnOnce(&WorkspaceStore, &str) -> Result<(), WorkspaceError>,
) {
    let open = cx.try_global::<Open>().and_then(|open| open.0.clone());
    if let Some(open) = open
        && let Err(error) = write(&open.store, &open.project)
    {
        let notice = Notice::new(Level::Error, title).detail(error.to_string());
        notify(notice, cx);
    }
}
