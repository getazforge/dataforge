//! The query tabs, the dock layout and the query history kept from one run of the app
//! to the next: restored when the window is built, saved when it closes or the app
//! quits. The window does not close over unsaved data source changes without asking.

pub(crate) mod docks;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

use df_core::workspace::{QueryHistory, SavedDocks, SavedTab, WorkspaceError, WorkspaceStore};
use gpui_kit::component::dock::DockArea;
use gpui_kit::*;

use crate::editor_area::EditorArea;

/// The one project there is, until the projects slice replaces it.
const PROJECT: &str = "default";

type Saved = (Option<Vec<SavedTab>>, Option<SavedDocks>, QueryHistory);

/// Lays out the docks as saved, opens the saved tabs, or the first console, and fills
/// the history; saves all three on the way out for as long as the returned
/// subscription lives.
pub fn restore<T: 'static>(
    config_dir: Option<PathBuf>,
    dock_area: &Entity<DockArea>,
    editors: &Entity<EditorArea>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Option<Subscription> {
    let Some(config_dir) = config_dir else {
        editors.update(cx, |editors, cx| editors.open_saved(None, window, cx));
        return None;
    };
    let store = WorkspaceStore::new(config_dir);
    let (tabs, unreadable) = match load(&store) {
        Ok((tabs, saved_docks, saved_history)) => {
            let history = editors.read(cx).history().clone();
            history.update(cx, |history, _| *history = saved_history);
            if let Some(saved_docks) = saved_docks {
                docks::apply(saved_docks, dock_area, window, cx);
            }
            (tabs, None)
        }
        Err(error) => {
            let error = format!(
                "{error}. It is left as it is: open tabs, dock sizes and query history will not be saved."
            );
            (None, Some(error))
        }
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
    let save = Rc::new(move |cx: &App| {
        // A file that did not load stays untouched, even if it can be read by now:
        // what is open did not come from it.
        if let Some(error) = &unreadable {
            eprintln!("workspace not saved: {error}");
            return;
        }
        let (Some(editors), Some(dock_area)) = (editors.upgrade(), dock_area.upgrade()) else {
            return;
        };
        if let Err(error) = store.save(PROJECT, &editors.read(cx).saved_tabs(cx)) {
            eprintln!("open tabs not saved: {error}");
        }
        if let Err(error) = store.save_history(PROJECT, editors.read(cx).history().read(cx)) {
            eprintln!("query history not saved: {error}");
        }
        if let Some(docks) = docks::read(dock_area.read(cx))
            && let Err(error) = store.save_docks(PROJECT, docks)
        {
            eprintln!("dock sizes not saved: {error}");
        }
    });
    let save_on_close = save.clone();
    window.on_window_should_close(cx, move |window, cx| {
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
    Some(cx.on_app_quit(move |_, cx| {
        save(cx);
        std::future::ready(())
    }))
}

/// The tabs and the docks, each `None` when it was never saved, and the history.
fn load(store: &WorkspaceStore) -> Result<Saved, WorkspaceError> {
    let tabs = store.load(PROJECT)?;
    let tabs = (!tabs.is_empty() || store.is_saved(PROJECT)).then_some(tabs);
    let docks = store.load_docks(PROJECT)?;
    Ok((tabs, docks, store.load_history(PROJECT)?))
}
