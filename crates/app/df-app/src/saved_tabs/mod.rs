//! The query tabs and their panes, the dock layout and the query history kept from one run of the app
//! to the next: restored when the window is built, saved shortly after they change and when
//! the window closes or the app quits.

pub(crate) mod docks;
mod keeper;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

use df_core::workspace::{
    OpenTab, QueryHistory, SavedLayout, SavedSplit, WorkspaceError, WorkspaceStore,
};
use gpui_kit::component::dock::DockArea;
use gpui_kit::*;

use crate::editor_area::EditorArea;
use keeper::Keeper;

/// The project the app starts on.
pub const DEFAULT_PROJECT: &str = "default";

struct Saved {
    /// `None` when they were never saved, as with the docks.
    tabs: Option<Vec<OpenTab>>,
    split: Option<SavedSplit>,
    docks: Option<SavedLayout>,
    history: QueryHistory,
}

/// Saves the open project and its query files: on demand, and on the way out for as long as it lives.
pub struct Saving {
    save: Rc<dyn Fn(&mut App)>,
    _on_quit: Subscription,
}

impl Saving {
    pub fn now(&self, cx: &mut App) {
        (self.save)(cx);
    }
}

/// Why the project's file cannot be loaded, as it is shown.
pub fn check(store: &WorkspaceStore, project: &str) -> Result<(), String> {
    load(store, project).map(drop).map_err(unreadable_message)
}

fn unreadable_message(error: WorkspaceError) -> String {
    format!(
        "{error}. It is left as it is: open tabs, dock sizes and query history will not be saved."
    )
}

/// Lays out the docks as saved for `project`, opens its saved tabs, or the first
/// console, and fills the history; while the returned [`Saving`] lives, all three are saved
/// as they change, and when the app quits.
pub fn restore<T: 'static>(
    config_dir: Option<PathBuf>,
    project: String,
    dock_area: &Entity<DockArea>,
    editors: &Entity<EditorArea>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Option<Saving> {
    let Some(config_dir) = config_dir else {
        editors.update(cx, |editors, cx| editors.open_saved(None, window, cx));
        return None;
    };
    let store = WorkspaceStore::new(config_dir);
    let (tabs, split, unreadable) = match load(&store, &project) {
        Ok(saved) => {
            let history = editors.read(cx).history().clone();
            history.update(cx, |history, _| *history = saved.history);
            if let Some(saved_docks) = saved.docks {
                docks::apply(saved_docks, dock_area, window, cx);
            }
            (saved.tabs, saved.split, None)
        }
        Err(error) => (None, None, Some(unreadable_message(error))),
    };
    editors.update(cx, |editors, cx| {
        editors.open_saved(tabs, window, cx);
        if let Some(split) = &split {
            editors.restore_split(split, window, cx);
        }
        if let Some(error) = &unreadable {
            editors.log_failure("Restore workspace".to_owned(), error.clone(), window, cx);
        }
    });

    let keeper = match unreadable {
        None => Some(cx.new(|cx| Keeper::new(store, project, editors, dock_area, cx))),
        // A file that did not load stays untouched, even if it can be read by now:
        // what is open did not come from it.
        Some(error) => {
            eprintln!("workspace not saved: {error}");
            None
        }
    };
    let editors = editors.downgrade();
    let save = Rc::new(move |cx: &mut App| {
        if let Some(editors) = editors.upgrade() {
            editors.update(cx, |editors, cx| editors.save_files(cx));
        }
        if let Some(keeper) = &keeper {
            keeper.update(cx, |keeper, cx| keeper.save(cx));
        }
    });
    let save_on_quit = save.clone();
    Some(Saving {
        save,
        _on_quit: cx.on_app_quit(move |_, cx| {
            save_on_quit(cx);
            std::future::ready(())
        }),
    })
}

fn load(store: &WorkspaceStore, project: &str) -> Result<Saved, WorkspaceError> {
    let tabs = store.load_tabs(project)?;
    let tabs = (!tabs.is_empty() || store.is_saved(project)).then_some(tabs);
    Ok(Saved {
        tabs,
        split: store.load_split(project)?,
        docks: store.load_docks(project)?,
        history: store.load_history(project)?,
    })
}
