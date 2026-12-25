//! The query tabs kept from one run of the app to the next: opened when the window is
//! built, saved when it closes or the app quits.

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

use df_core::workspace::{SavedTab, WorkspaceError, WorkspaceStore};
use gpui_kit::*;

use crate::editor_area::EditorArea;

/// The one project there is, until the projects slice replaces it.
const PROJECT: &str = "default";

/// Opens the saved tabs, or the first console, and saves what is open on the way out
/// for as long as the returned subscription lives.
pub fn restore<T: 'static>(
    config_dir: Option<PathBuf>,
    editors: &Entity<EditorArea>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Option<Subscription> {
    let Some(config_dir) = config_dir else {
        editors.update(cx, |editors, cx| editors.open_saved(None, window, cx));
        return None;
    };
    let store = WorkspaceStore::new(config_dir);
    let unreadable = editors.update(cx, |editors, cx| match load(&store) {
        Ok(tabs) => {
            editors.open_saved(tabs, window, cx);
            None
        }
        Err(error) => {
            editors.open_saved(None, window, cx);
            let error = format!("{error}. It is left as it is: open tabs will not be saved.");
            editors.log_failure("Restore open tabs".to_owned(), error.clone(), window, cx);
            Some(error)
        }
    });

    let editors = editors.downgrade();
    let save = Rc::new(move |cx: &App| {
        // A file that did not load stays untouched, even if it can be read by now:
        // what is open did not come from it.
        if let Some(error) = &unreadable {
            eprintln!("open tabs not saved: {error}");
            return;
        }
        let Some(editors) = editors.upgrade() else {
            return;
        };
        if let Err(error) = store.save(PROJECT, &editors.read(cx).saved_tabs(cx)) {
            eprintln!("open tabs not saved: {error}");
        }
    });
    let save_on_close = save.clone();
    window.on_window_should_close(cx, move |_, cx| {
        save_on_close(cx);
        true
    });
    Some(cx.on_app_quit(move |_, cx| {
        save(cx);
        std::future::ready(())
    }))
}

/// `None` when nothing was ever saved.
fn load(store: &WorkspaceStore) -> Result<Option<Vec<SavedTab>>, WorkspaceError> {
    let tabs = store.load(PROJECT)?;
    Ok((!tabs.is_empty() || store.is_saved(PROJECT)).then_some(tabs))
}
