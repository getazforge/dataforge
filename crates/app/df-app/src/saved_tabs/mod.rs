//! The query tabs, the dock layout and the query history kept from one run of the app
//! to the next: restored when the window is built, saved when it closes or the app
//! quits. The window does not close over unsaved data source changes without asking.

pub(crate) mod docks;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

use df_core::workspace::{OpenTab, QueryHistory, SavedLayout, WorkspaceError, WorkspaceStore};
use gpui_kit::component::dock::DockArea;
use gpui_kit::*;

use crate::editor_area::EditorArea;

/// The project the app starts on.
pub const DEFAULT_PROJECT: &str = "default";

type Saved = (Option<Vec<OpenTab>>, Option<SavedLayout>, QueryHistory);

/// Whether the window may close now; it saves first, and asks about unsaved data sources.
pub type MayClose = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

/// Saves the open project and its query files: on demand, and on the way out for as long as it lives.
pub struct Saving {
    save: Rc<dyn Fn(&mut App)>,
    may_close: MayClose,
    _on_quit: Subscription,
}

impl Saving {
    pub fn now(&self, cx: &mut App) {
        (self.save)(cx);
    }

    pub fn may_close(&self) -> MayClose {
        self.may_close.clone()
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
/// console, and fills the history; the returned [`Saving`] saves all three, as does
/// closing the window.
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
    let (tabs, unreadable) = match load(&store, &project) {
        Ok((tabs, saved_docks, saved_history)) => {
            let history = editors.read(cx).history().clone();
            history.update(cx, |history, _| *history = saved_history);
            if let Some(saved_docks) = saved_docks {
                docks::apply(saved_docks, dock_area, window, cx);
            }
            (tabs, None)
        }
        Err(error) => (None, Some(unreadable_message(error))),
    };
    editors.update(cx, |editors, cx| {
        editors.open_saved(tabs, window, cx);
        if let Some(error) = &unreadable {
            editors.log_failure("Restore workspace".to_owned(), error.clone(), window, cx);
        }
    });

    let editors = editors.downgrade();
    let closing_editors = editors.clone();
    let dock_area = dock_area.downgrade();
    let save = Rc::new(move |cx: &mut App| {
        if let Some(editors) = editors.upgrade() {
            editors.update(cx, |editors, cx| editors.save_files(cx));
        }
        // A file that did not load stays untouched, even if it can be read by now:
        // what is open did not come from it.
        if let Some(error) = &unreadable {
            eprintln!("workspace not saved: {error}");
            return;
        }
        let (Some(editors), Some(dock_area)) = (editors.upgrade(), dock_area.upgrade()) else {
            return;
        };
        if let Err(error) = store.save_tabs(&project, &editors.read(cx).open_tabs(cx)) {
            eprintln!("open tabs not saved: {error}");
        }
        if let Err(error) = store.save_history(&project, editors.read(cx).history().read(cx)) {
            eprintln!("query history not saved: {error}");
        }
        if let Some(docks) = docks::read(dock_area.read(cx))
            && let Err(error) = store.save_docks(&project, docks)
        {
            eprintln!("dock sizes not saved: {error}");
        }
    });
    let save_on_close = save.clone();
    let may_close = Rc::new(move |window: &mut Window, cx: &mut App| {
        let save = save_on_close.clone();
        let close = {
            let save = save.clone();
            move |window: &mut Window, cx: &mut App| {
                save(cx);
                window.remove_window();
            }
        };
        let may_close = closing_editors.upgrade().is_none_or(|editors| {
            editors.update(cx, |editors, cx| {
                editors.may_close_window(close, window, cx)
            })
        });
        if may_close {
            save(cx);
        }
        may_close
    });
    let should_close = may_close.clone();
    window.on_window_should_close(cx, move |window, cx| should_close(window, cx));
    let save_on_quit = save.clone();
    Some(Saving {
        save,
        may_close,
        _on_quit: cx.on_app_quit(move |_, cx| {
            save_on_quit(cx);
            std::future::ready(())
        }),
    })
}

/// The tabs and the docks, each `None` when it was never saved, and the history.
fn load(store: &WorkspaceStore, project: &str) -> Result<Saved, WorkspaceError> {
    let tabs = store.load_tabs(project)?;
    let tabs = (!tabs.is_empty() || store.is_saved(project)).then_some(tabs);
    let docks = store.load_docks(project)?;
    Ok((tabs, docks, store.load_history(project)?))
}
