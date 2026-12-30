//! The data sources tab: one at most, among the consoles and never saved with them.
//! With unsaved changes, closing it or the window first asks what to do with them.

use std::rc::Rc;

use df_core::connection::BundledDriver;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::dock::{PanelId, panel_handle, register_panel};
use gpui_kit::component::{Disableable, WindowExt, h_flex};
use gpui_kit::*;

use super::EditorArea;
use super::closing_window::ask_about_pending;
pub(super) use crate::data_sources::Then;
use crate::data_sources::{
    Applied, ApplyRequested, CloseRequested, DataSourcesPanel, LeaveRequested, PANEL_NAME,
};
use crate::settings_page::StorageChanged;

pub(super) struct Tab {
    panel: Entity<DataSourcesPanel>,
    /// The dialog about unsaved changes opened last, which may be closed by now.
    dialog: Option<DialogId>,
    /// Out of sight, and gone once its changes are written.
    closing: bool,
    /// What waits for the changes to be written.
    then: Vec<Then>,
    _subscriptions: [Subscription; 5],
}

impl EditorArea {
    /// Shows the data sources tab, opening it in the active group when there is none.
    pub fn open_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.data_sources_panel(window, cx);
        self.show_tab(&panel, window, cx);
        if let Some(tab) = &mut self.data_sources {
            tab.closing = false;
        }
    }

    /// Shows the data sources tab with a new data source of `driver`'s engine, next
    /// to whatever it has unsaved.
    pub fn add_data_source(
        &mut self,
        driver: BundledDriver,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_data_sources(window, cx);
        self.once_written(
            move |panel, window, cx| panel.create(driver, window, cx),
            window,
            cx,
        );
    }

    /// Shows the data sources tab with the one saved as `name` in its form.
    pub fn edit_data_source(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_data_sources(window, cx);
        let name = name.to_owned();
        self.once_written(
            move |panel, window, cx| panel.edit_saved(&name, window, cx),
            window,
            cx,
        );
    }

    /// Does `act` on the tab, after the changes being written, if any.
    fn once_written(
        &mut self,
        act: impl Fn(&mut DataSourcesPanel, &mut Window, &mut Context<DataSourcesPanel>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = &mut self.data_sources else {
            return;
        };
        if tab.panel.read(cx).is_applying() {
            let panel = tab.panel.clone();
            tab.then.push(Rc::new(move |window, cx| {
                panel.update(cx, |panel, cx| act(panel, window, cx));
            }));
        } else {
            tab.panel.update(cx, |panel, cx| act(panel, window, cx));
        }
    }

    #[cfg(test)]
    pub fn data_sources(&self) -> Option<&Entity<DataSourcesPanel>> {
        self.data_sources.as_ref().map(|tab| &tab.panel)
    }

    pub(super) fn data_sources_id(&self) -> Option<PanelId> {
        let tab = self.data_sources.as_ref()?;
        Some(PanelId::from(tab.panel.entity_id()))
    }

    /// Lets a layout being loaded find the tab.
    pub(super) fn register_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The registry outlives the load, and must not keep the panel alive.
        let panel = self.data_sources_panel(window, cx).downgrade();
        register_panel(cx, PANEL_NAME, move |_, _, _| {
            #[expect(
                clippy::expect_used,
                reason = "`data_sources` holds the panel while the area loads"
            )]
            let panel = panel.upgrade().expect("the tab is open");
            panel_handle(panel)
        });
    }

    /// The tab's panel, loaded from disk when there is none.
    fn data_sources_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DataSourcesPanel> {
        if let Some(tab) = &self.data_sources {
            return tab.panel.clone();
        }
        let config_dir = self.config_dir.as_deref();
        let sources = self.sources.clone();
        let panel = cx.new(|cx| DataSourcesPanel::new(config_dir, sources, window, cx));
        let focus_handle = panel.focus_handle(cx);
        let id = PanelId::from(panel.entity_id());
        let subscriptions = [
            cx.on_focus_in(&focus_handle, window, move |this, _, cx| {
                this.leave_hidden_console(id, cx)
            }),
            cx.subscribe_in(&panel, window, |this, _, _: &CloseRequested, window, cx| {
                this.close_data_sources(window, cx)
            }),
            cx.subscribe_in(&panel, window, Self::apply_requested),
            cx.subscribe_in(&panel, window, Self::sources_applied),
            cx.subscribe_in(
                &panel,
                window,
                |this, _, leave: &LeaveRequested, window, cx| {
                    let LeaveRequested { discard, then } = leave;
                    this.ask_about_unsaved_sources(discard.clone(), then.clone(), window, cx);
                },
            ),
        ];
        self.data_sources = Some(Tab {
            panel: panel.clone(),
            dialog: None,
            closing: false,
            then: Vec::new(),
            _subscriptions: subscriptions,
        });
        panel
    }

    /// Closes the tab, asking first when it has unsaved changes. While they are written it
    /// only leaves the screen.
    fn close_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = &mut self.data_sources
            && tab.panel.read(cx).is_applying()
        {
            tab.closing = true;
            let panel = tab.panel.clone();
            self.undock_tab(panel, window, cx);
            return;
        }
        if !self.has_unsaved_sources(cx) {
            self.remove_data_sources(window, cx);
            return;
        }
        let editors = cx.entity();
        let remove = move |window: &mut Window, cx: &mut App| {
            editors.update(cx, |editors, cx| editors.remove_data_sources(window, cx));
        };
        let remove: Then = Rc::new(remove);
        self.ask_about_unsaved_sources(remove.clone(), remove, window, cx);
    }

    /// Whether the window may close as far as the data sources go. With unsaved changes it
    /// may not: they are asked about first, and `then` runs once they are out of the way.
    pub(super) fn sources_let_close(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(tab) = &mut self.data_sources
            && tab.panel.read(cx).is_applying()
        {
            tab.then.push(then);
            return false;
        }
        if !self.has_unsaved_sources(cx) {
            return true;
        }
        self.ask_about_unsaved_sources(then.clone(), then, window, cx);
        false
    }

    /// Keeps the tab from writing the storage mode it was loaded with over the new one.
    pub(super) fn storage_changed(
        &mut self,
        changed: &StorageChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = &self.data_sources {
            tab.panel
                .update(cx, |panel, cx| panel.storage_changed(changed, window, cx));
        }
    }

    fn has_unsaved_sources(&self, cx: &App) -> bool {
        self.data_sources
            .as_ref()
            .is_some_and(|tab| tab.panel.read(cx).has_unsaved_changes())
    }

    /// Asks whether to drop or write the unsaved changes, which leads to `discard`, or to
    /// `then` once they are written; Cancel leaves everything as it is.
    fn ask_about_unsaved_sources(
        &mut self,
        discard: Then,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editors = cx.entity();
        let Some(tab) = &mut self.data_sources else {
            return;
        };
        // The last request is the one answered: two dialogs would ask the same twice.
        if let Some(dialog) = tab.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
        let panel = tab.panel.clone();
        tab.dialog = Some(window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Unsaved data sources")
                .close_button(false)
                .overlay_closable(false)
                // Enter writes nothing: the answer takes a click.
                .on_ok(|_, _, _| false)
                .child(answers(
                    &editors,
                    panel.read(cx).can_apply(),
                    discard.clone(),
                    then.clone(),
                ))
        }));
    }

    fn apply_requested(
        &mut self,
        panel: &Entity<DataSourcesPanel>,
        requested: &ApplyRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = panel.clone();
        let write = match requested {
            ApplyRequested::Apply => DataSourcesPanel::apply,
            ApplyRequested::Confirm => DataSourcesPanel::confirm,
        };
        let apply = move |_: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            panel.update(cx, |panel, cx| write(panel, window, cx));
        };
        self.ask_before_applying(apply, window, cx);
    }

    /// Writes the changes, then goes on with `then` if that works.
    fn apply_data_sources(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let apply = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(tab) = &mut this.data_sources {
                tab.then.push(then.clone());
                tab.panel.update(cx, |panel, cx| panel.apply(window, cx));
            }
        };
        self.ask_before_applying(apply, window, cx);
    }

    /// Goes on with `apply`, asking first when the sessions it ends have work open.
    fn ask_before_applying(
        &mut self,
        apply: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = &self.data_sources else {
            return;
        };
        let ended = tab.panel.read(cx).ended_by_applying(cx);
        let lost: Vec<_> = ended
            .iter()
            .flat_map(|key| self.lost_with(*key, cx))
            .collect();
        if lost.is_empty() {
            return apply(self, window, cx);
        }
        let editors = cx.entity();
        let discard = move |window: &mut Window, cx: &mut App| {
            editors.update(cx, |editors, cx| apply(editors, window, cx));
        };
        ask_about_pending(lost.join("\n"), Rc::new(discard), window, cx);
    }

    /// Goes on with what waited for the changes, or shows the tab, which says why they could
    /// not be written.
    fn sources_applied(
        &mut self,
        panel: &Entity<DataSourcesPanel>,
        applied: &Applied,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = &mut self.data_sources else {
            return;
        };
        let (then, closing) = (std::mem::take(&mut tab.then), tab.closing);
        match applied {
            Applied::Written => {
                if closing {
                    self.data_sources = None;
                }
                for then in then {
                    window.defer(cx, move |window, cx| then(window, cx));
                }
            }
            Applied::Refused => {
                tab.closing = false;
                self.show_tab(panel, window, cx);
            }
        }
    }

    fn remove_data_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.data_sources.take() else {
            return;
        };
        self.undock_tab(tab.panel, window, cx);
    }
}

/// The buttons of the dialog about unsaved changes. Each closes it.
fn answers(
    editors: &Entity<EditorArea>,
    can_apply: bool,
    discard: Then,
    then: Then,
) -> impl IntoElement {
    let button = |id: &'static str, label: &'static str| Button::new(id).label(label);
    let editors = editors.clone();
    h_flex()
        .justify_end()
        .gap_2()
        .child(
            button("close-sources-cancel", "Cancel")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            button("close-sources-discard", "Discard")
                .danger()
                .on_click(move |_, window, cx| {
                    // The focus the dialog gives back comes first, then `then` moves it.
                    window.close_dialog(cx);
                    discard(window, cx);
                }),
        )
        .child(
            button("close-sources-apply", "Apply")
                .primary()
                .disabled(!can_apply)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    editors.update(cx, |editors, cx| {
                        editors.apply_data_sources(then.clone(), window, cx);
                    });
                }),
        )
}
