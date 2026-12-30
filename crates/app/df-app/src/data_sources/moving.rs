//! Going from one data source to another: choosing, adding, copying and removing. What is
//! unsaved in the one shown is asked about before it is left.

use std::rc::Rc;

use df_core::connection::BundledDriver;
use df_core::connection_form::SourceId;
use gpui_kit::*;

use super::choices::Section;
use super::form::Field;
use super::picker::{EnginePicker, PickerEvent};
use super::{DataSourcesPanel, LeaveRequested};

impl DataSourcesPanel {
    /// Goes on with `then`, which shows something else; with unsaved changes in the data
    /// source shown, only once they are written or dropped.
    fn leave(
        &mut self,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_shown_unsaved() {
            return then(self, window, cx);
        }
        let (then, panel) = (Rc::new(then), cx.entity());
        let discard = {
            let (then, panel) = (then.clone(), panel.clone());
            move |window: &mut Window, cx: &mut App| {
                panel.update(cx, |this, cx| {
                    if this.revert_shown(window, cx) {
                        then(this, window, cx);
                    }
                });
            }
        };
        let then = move |window: &mut Window, cx: &mut App| {
            panel.update(cx, |this, cx| then(this, window, cx));
        };
        cx.emit(LeaveRequested {
            discard: Rc::new(discard),
            then: Rc::new(then),
        });
    }

    fn is_shown_unsaved(&self) -> bool {
        let (Ok(session), Some(shown)) = (&self.session, self.selected) else {
            return false;
        };
        let changes = session.editor.changes();
        self.has_refused_text() || changes.iter().any(|change| change.id == shown)
    }

    /// Whether the data source shown is back to what is saved of it.
    fn revert_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (Ok(session), Some(shown)) = (&mut self.session, self.selected) else {
            return false;
        };
        if let Err(error) = session.editor.revert(shown) {
            self.failure = Some(error.to_string().into());
            cx.notify();
            return false;
        }
        session.forget_written();
        self.select_kept(window, cx);
        true
    }

    /// Shows `id`, leaving the picker.
    pub(super) fn switch_to(&mut self, id: SourceId, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected == Some(id) {
            self.picker = None;
            cx.notify();
            return;
        }
        self.leave(
            move |this, window, cx| this.select(Some(id), window, cx),
            window,
            cx,
        );
    }

    /// Shows the data source saved as `name`, unless it is to be removed.
    pub fn edit_saved(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(session) = &self.session else {
            return;
        };
        let mut names = session.editor.stored_names();
        let saved = names.find_map(|(id, stored)| (stored == name).then_some(id));
        drop(names);
        let saved = saved.filter(|id| session.editor.get(*id).is_some());
        if let Some(saved) = saved {
            self.switch_to(saved, window, cx);
        }
    }

    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.new(|cx| EnginePicker::new(window, cx));
        let events = cx.subscribe_in(&picker, window, Self::picked);
        picker.focus_handle(cx).focus(window, cx);
        self.picker = Some((picker, events));
        cx.notify();
    }

    fn picked(
        &mut self,
        _: &Entity<EnginePicker>,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickerEvent::Picked(driver) => self.create(*driver, window, cx),
            PickerEvent::Dismiss => {
                self.picker = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
        }
    }

    /// Adds a data source of `driver`'s engine, selects it and asks for its name.
    pub fn create(&mut self, driver: BundledDriver, window: &mut Window, cx: &mut Context<Self>) {
        let create = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Ok(session) = &mut this.session {
                let id = session.editor.create(driver);
                this.added(id, window, cx);
            }
        };
        self.leave(create, window, cx);
    }

    /// Adds a DDL data source, selects it and asks for its name.
    pub(super) fn create_ddl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let create = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Ok(session) = &mut this.session {
                let id = session.editor.create_ddl();
                this.added(id, window, cx);
            }
        };
        self.leave(create, window, cx);
    }

    fn added(&mut self, id: SourceId, window: &mut Window, cx: &mut Context<Self>) {
        self.section = Section::General;
        self.select(Some(id), window, cx);
        self.inputs
            .get(Field::Name)
            .focus_handle(cx)
            .focus(window, cx);
    }

    pub(super) fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected else {
            return;
        };
        let duplicate = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let Ok(session) = &mut this.session else {
                return;
            };
            // One that was never written is gone with its changes.
            let Some(original) = session.editor.get(id).cloned() else {
                return;
            };
            if let Ok(copy) = session.editor.duplicate(id) {
                session.copies.push((copy, original));
                this.select(Some(copy), window, cx);
            }
        };
        self.leave(duplicate, window, cx);
    }

    /// Removes the selected data source and selects the one that takes its place.
    pub(super) fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let position = self.ids().iter().position(|id| Some(*id) == self.selected);
        let (Ok(session), Some(id), Some(position)) = (&mut self.session, self.selected, position)
        else {
            return;
        };
        if session.editor.delete(id).is_ok() {
            let ids = self.ids();
            let next = ids.get(position).or_else(|| ids.last()).copied();
            self.select(next, window, cx);
        }
    }
}
