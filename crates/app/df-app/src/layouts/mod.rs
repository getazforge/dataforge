//! The named dock layouts: the commands that save, restore and manage them, and the
//! dialogs those open. The core's store keeps them.

mod list;
pub(crate) mod prompt;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use df_core::commands::Command;
use df_core::workspace::{LayoutError, LayoutStore};
use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui_kit::*;

use crate::dialog::{DialogBody, open_dialog};
use crate::editor_area::EditorArea;
use crate::saved_tabs::docks;
use list::{ListEvent, ListView};
use prompt::{PromptView, Submitted};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutCommand {
    SaveAs,
    SaveChanges,
    Restore,
    Manage,
}

impl LayoutCommand {
    pub fn of(command: &Command) -> Option<Self> {
        match command.id() {
            "save_layout_as" => Some(Self::SaveAs),
            "save_layout_changes" => Some(Self::SaveChanges),
            "restore_layout" => Some(Self::Restore),
            "layouts" => Some(Self::Manage),
            _ => None,
        }
    }
}

/// Which layout commands can run now.
#[derive(Clone, Copy)]
pub struct Available {
    store: bool,
    restore: bool,
}

impl Available {
    pub fn accepts(self, command: LayoutCommand) -> bool {
        match command {
            LayoutCommand::Restore => self.restore,
            _ => self.store,
        }
    }
}

/// What the name or delete dialog does when submitted.
enum Change {
    SaveNew,
    Rename(String),
    Delete(String),
}

pub struct Layouts {
    /// `None` without a configuration folder, where the commands are disabled.
    store: Option<LayoutStore>,
    dock_area: Entity<DockArea>,
    editors: Entity<EditorArea>,
    /// The open list of layouts, under any dialog it opened.
    list: Option<(Entity<ListView>, DialogId, Subscription)>,
    prompt: Option<Subscription>,
}

impl Layouts {
    pub fn new(
        config_dir: Option<PathBuf>,
        dock_area: Entity<DockArea>,
        editors: Entity<EditorArea>,
    ) -> Self {
        Self {
            store: config_dir.map(LayoutStore::new),
            dock_area,
            editors,
            list: None,
            prompt: None,
        }
    }

    pub fn available(&self) -> Available {
        Available {
            store: self.store.is_some(),
            // With a file that cannot be read, restoring stays enabled to report why.
            restore: self.store.is_some() && !matches!(self.current(), Ok(None)),
        }
    }

    pub fn run(&mut self, command: LayoutCommand, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.is_none() {
            return;
        }
        match command {
            LayoutCommand::SaveAs => self.save_as(window, cx),
            LayoutCommand::SaveChanges => self.save_changes(window, cx),
            LayoutCommand::Restore => self.restore_current(window, cx),
            LayoutCommand::Manage => self.manage(window, cx),
        }
    }

    fn current(&self) -> Result<Option<String>, LayoutError> {
        let Some(store) = &self.store else {
            return Ok(None);
        };
        let current = store.list()?.into_iter().find(|layout| layout.current);
        Ok(current.map(|layout| layout.name))
    }

    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| PromptView::name("", "Save", window, cx));
        self.ask("New layout", view, Change::SaveNew, window, cx);
    }

    /// Saves into the current layout, or asks for a name when there is none.
    fn save_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.current().and_then(|current| {
            let Some(name) = current else {
                return Ok(false);
            };
            if let (Some(store), Some(docks)) = (&self.store, docks::read(self.dock_area.read(cx)))
            {
                store.save_changes(&name, docks)?;
            }
            Ok(true)
        });
        match saved {
            Ok(true) => {}
            Ok(false) => self.save_as(window, cx),
            Err(error) => self.report("Save layout changes", error, window, cx),
        }
    }

    fn restore_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restored = self.current().and_then(|current| match current {
            Some(name) => self.apply(&name, window, cx),
            None => Ok(()),
        });
        if let Err(error) = restored {
            self.report("Restore current layout", error, window, cx);
        }
    }

    fn apply(&self, name: &str, window: &mut Window, cx: &mut App) -> Result<(), LayoutError> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let saved = store.restore(name)?;
        // A zoomed panel covers the docks.
        self.dock_area
            .update(cx, |area, cx| area.set_zoomed_out(window, cx));
        docks::apply(saved, &self.dock_area, window, cx);
        Ok(())
    }

    /// Logs a failure that no dialog can show, and opens the output dock on it.
    fn report(&self, what: &str, error: LayoutError, window: &mut Window, cx: &mut App) {
        self.dock_area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            if !area.is_dock_open(DockPlacement::Bottom) {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
        self.editors.update(cx, |editors, cx| {
            editors.log_failure(what.to_owned(), error.to_string(), window, cx);
        });
    }

    fn manage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|_| ListView::default());
        self.refresh(&view, cx);
        let events = cx.subscribe_in(&view, window, Self::chosen);
        let dialog = open_dialog("Layouts".into(), &view, window, cx);
        self.list = Some((view, dialog, events));
    }

    fn refresh(&self, list: &Entity<ListView>, cx: &mut App) {
        if let Some(store) = &self.store {
            let layouts = store.list();
            list.update(cx, |list, cx| list.show(layouts, cx));
        }
    }

    fn chosen(
        &mut self,
        view: &Entity<ListView>,
        event: &ListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListEvent::Apply(name) => match self.apply(name, window, cx) {
                Ok(()) => {
                    if let Some((_, dialog, _)) = &self.list {
                        window.close_dialog_by_id(*dialog, cx);
                    }
                }
                Err(error) => view.update(cx, |view, cx| view.failed(error.to_string(), cx)),
            },
            ListEvent::Rename(name) => {
                let prompt = cx.new(|cx| PromptView::name(name, "Rename", window, cx));
                let change = Change::Rename(name.clone());
                self.ask("Rename layout", prompt, change, window, cx);
            }
            ListEvent::Delete(name) => {
                let question = format!("Delete `{name}`?");
                let prompt = cx.new(|_| PromptView::confirm(question, "Delete"));
                let change = Change::Delete(name.clone());
                self.ask("Delete layout", prompt, change, window, cx);
            }
        }
    }

    /// Opens a dialog that makes `change` when submitted, and stays to show why not.
    fn ask(
        &mut self,
        title: &'static str,
        view: Entity<PromptView>,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = open_dialog(title.into(), &view, window, cx);
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, view, Submitted(typed): &Submitted, window, cx| match this
                .make(&change, typed, cx)
            {
                Ok(()) => {
                    window.close_dialog_by_id(dialog, cx);
                    if let Some((list, ..)) = &this.list {
                        this.refresh(&list.clone(), cx);
                    }
                }
                Err(error) => view.update(cx, |view, cx| view.failed(error.to_string(), cx)),
            },
        );
        self.prompt = Some(events);
    }

    fn make(&self, change: &Change, typed: &str, cx: &App) -> Result<(), LayoutError> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        match change {
            // The dialog is modal: the docks are as they were when it opened.
            Change::SaveNew => match docks::read(self.dock_area.read(cx)) {
                Some(docks) => store.save_new(typed, docks),
                None => Ok(()),
            },
            Change::Rename(name) => store.rename(name, typed),
            Change::Delete(name) => store.delete(name),
        }
    }
}
