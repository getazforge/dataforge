//! The data sources window. With unsaved changes, closing it or the main window first asks
//! what to do with them.

use std::rc::Rc;

use df_core::connection::BundledDriver;
use df_driver_api::ConnectionConfig;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::{Disableable, WindowExt, h_flex};
use gpui_kit::*;

use super::tool_window::{ToolWindow, subscribe_in};
use super::{CloseRequested, Windows};
use crate::backend::SourceKey;
use crate::data_sources::{
    Applied, ApplyRequested, DataSourcesPanel, LeaveRequested, Then, not_saved,
};
use crate::editor_area::ask_about_pending;
use crate::settings_page::StorageChanged;

pub(super) struct DataSources {
    pub window: ToolWindow<DataSourcesPanel>,
    /// The dialog about unsaved changes opened last, which may be closed by now.
    dialog: Option<DialogId>,
    /// Asked to close, which it does once its changes are written.
    closing: bool,
    /// What waits for the changes to be written.
    then: Vec<Then>,
}

impl Windows {
    pub fn open_data_sources(&mut self, cx: &mut Context<Self>) {
        self.once_idle(Self::show_data_sources, cx);
    }

    fn show_data_sources(&mut self, cx: &mut Context<Self>) {
        if let Some(kept) = self.data_sources.as_mut().filter(|kept| !kept.window.lost) {
            kept.closing = false;
            return kept.window.show(cx);
        }
        let (config_dir, sources) = (self.config_dir.clone(), self.sources.clone());
        let window = ToolWindow::open(
            |windows| windows.data_sources.as_mut().map(|kept| &mut kept.window),
            0,
            move |window, cx| {
                cx.new(|cx| DataSourcesPanel::new(config_dir.as_deref(), sources, window, cx))
            },
            |panel, window, cx| {
                vec![
                    subscribe_in(panel, window, Self::close_requested, cx),
                    subscribe_in(panel, window, Self::apply_requested, cx),
                    subscribe_in(panel, window, Self::sources_applied, cx),
                    subscribe_in(panel, window, Self::leave_requested, cx),
                ]
            },
            self.config_dir.as_deref(),
            cx,
        );
        self.data_sources = Some(DataSources {
            window,
            dialog: None,
            closing: false,
            then: Vec::new(),
        });
    }

    /// Opens the window with a new data source of `driver`'s engine, next to whatever it
    /// has unsaved.
    pub fn add_data_source(&mut self, driver: BundledDriver, cx: &mut Context<Self>) {
        let create = move |this: &mut Self, cx: &mut Context<Self>| {
            this.show_data_sources(cx);
            this.once_written(
                move |panel, window, cx| panel.create(driver, window, cx),
                cx,
            );
        };
        self.once_idle(create, cx);
    }

    /// Opens the window with the data source saved as `name` in its form.
    pub fn edit_data_source(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.to_owned();
        let edit = move |this: &mut Self, cx: &mut Context<Self>| {
            this.show_data_sources(cx);
            this.once_written(
                move |panel, window, cx| panel.edit_saved(&name, window, cx),
                cx,
            );
        };
        self.once_idle(edit, cx);
    }

    /// Does `act` in the window, after the changes being written, if any.
    pub(super) fn once_written(
        &mut self,
        act: impl Fn(&mut DataSourcesPanel, &mut Window, &mut Context<DataSourcesPanel>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(kept) = &mut self.data_sources else {
            return;
        };
        match kept.window.view().cloned() {
            Some(panel) if panel.read(cx).is_applying() => {
                kept.then.push(Rc::new(move |window, cx| {
                    panel.update(cx, |panel, cx| act(panel, window, cx));
                }));
            }
            _ => kept.window.when_open(
                move |panel, window, cx| panel.update(cx, |panel, cx| act(panel, window, cx)),
                cx,
            ),
        }
    }

    #[cfg(test)]
    pub fn data_sources(&self) -> Option<&Entity<DataSourcesPanel>> {
        self.sources_panel()
    }

    fn sources_panel(&self) -> Option<&Entity<DataSourcesPanel>> {
        self.data_sources.as_ref()?.window.view()
    }

    /// Closes the window, asking first when it has unsaved changes, and after the ones
    /// being written.
    fn close_requested(
        &mut self,
        _: &Entity<DataSourcesPanel>,
        _: &CloseRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.sources_panel().map(|panel| panel.read(cx)) else {
            return;
        };
        let (applying, unsaved) = (panel.is_applying(), panel.has_unsaved_changes());
        if applying && let Some(kept) = &mut self.data_sources {
            kept.closing = true;
        } else if unsaved {
            let windows = cx.entity();
            let remove: Then = Rc::new(move |_, cx| {
                windows.update(cx, |windows, cx| windows.remove_data_sources(cx));
            });
            self.ask_about_sources(remove.clone(), remove, window, cx);
        } else {
            self.remove_data_sources(cx);
        }
    }

    /// Whether nothing would be lost by closing the window. Otherwise it is asked about in
    /// it, and `then` runs once there is not.
    pub(super) fn sources_let_close(&mut self, then: &Then, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.sources_panel().cloned() else {
            return true;
        };
        let (applying, unsaved) = {
            let panel = panel.read(cx);
            (panel.is_applying(), panel.has_unsaved_changes())
        };
        let Some(kept) = &mut self.data_sources else {
            return true;
        };
        if applying {
            kept.then.push(then.clone());
            return false;
        }
        if !unsaved {
            return true;
        }
        let (windows, then) = (cx.weak_entity(), then.clone());
        kept.window.when_open(
            move |_, window, cx| {
                window.activate_window();
                let after = then.clone();
                let discard = move |window: &mut Window, cx: &mut App| {
                    panel.update(cx, |panel, cx| panel.discard(window, cx));
                    after(window, cx);
                };
                // Fails only once the main window has gone.
                let _ = windows.update(cx, |windows, cx| {
                    windows.ask_about_sources(Rc::new(discard), then, window, cx);
                });
            },
            cx,
        );
        false
    }

    /// Keeps the window from writing the storage mode it was loaded with over the new one.
    pub(super) fn storage_changed(&mut self, changed: &StorageChanged, cx: &mut Context<Self>) {
        let changed = changed.clone();
        if let Some(kept) = &mut self.data_sources {
            kept.window.when_open(
                move |panel, window, cx| {
                    panel.update(cx, |panel, cx| panel.storage_changed(&changed, window, cx));
                },
                cx,
            );
        }
    }

    /// Saves the certificate the user trusts for `server`, and keeps the window from writing
    /// the data source it was loaded with over it. Whether it was saved.
    pub fn trust_certificate(
        &mut self,
        server: &ConnectionConfig,
        pem: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(store) = self.sources.read(cx).store().cloned() else {
            return false;
        };
        let name = server.name.clone();
        if let Err(error) = store.trust_certificate(&name, server, pem) {
            not_saved(error.to_string(), cx);
            return false;
        }
        self.sources
            .update(cx, |sources, cx| sources.reload(&[], cx));
        if let Some(kept) = &mut self.data_sources {
            let pem = pem.to_owned();
            kept.window.when_open(
                move |panel, _, cx| {
                    panel.update(cx, |panel, cx| panel.certificate_written(&name, &pem, cx));
                },
                cx,
            );
        }
        true
    }

    /// Asks whether to drop or write the unsaved changes, which leads to `discard`, or to
    /// `then` once they are written; Cancel leaves everything as it is.
    fn ask_about_sources(
        &mut self,
        discard: Then,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let windows = cx.entity();
        let Some(panel) = self.sources_panel().cloned() else {
            return;
        };
        let Some(kept) = &mut self.data_sources else {
            return;
        };
        // The last request is the one answered: two dialogs would ask the same twice.
        if let Some(dialog) = kept.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
        kept.dialog = Some(window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Unsaved data sources")
                .close_button(false)
                .overlay_closable(false)
                // Enter writes nothing: the answer takes a click.
                .on_ok(|_, _, _| false)
                .child(answers(
                    &windows,
                    panel.read(cx).can_apply(),
                    discard.clone(),
                    then.clone(),
                ))
        }));
    }

    fn leave_requested(
        &mut self,
        _: &Entity<DataSourcesPanel>,
        LeaveRequested { discard, then }: &LeaveRequested,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_about_sources(discard.clone(), then.clone(), window, cx);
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
            if let Some(kept) = &mut this.data_sources {
                kept.then.push(then.clone());
            }
            if let Some(panel) = this.sources_panel().cloned() {
                panel.update(cx, |panel, cx| panel.apply(window, cx));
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
        let Some(panel) = self.sources_panel() else {
            return;
        };
        let ended = panel.read(cx).ended_by_applying(cx);
        self.ask_before_ending(&ended, apply, window, cx);
    }

    /// Goes on with `apply`, asking first when the sources it ends have work open.
    pub(super) fn ask_before_ending(
        &mut self,
        ended: &[SourceKey],
        apply: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editors = self.editors.read(cx);
        let lost: Vec<_> = ended
            .iter()
            .flat_map(|key| editors.lost_with(*key, cx))
            .collect();
        if lost.is_empty() {
            return apply(self, window, cx);
        }
        let windows = cx.entity();
        let discard = move |window: &mut Window, cx: &mut App| {
            windows.update(cx, |windows, cx| apply(windows, window, cx));
        };
        ask_about_pending(lost.join("\n"), Rc::new(discard), window, cx);
    }

    /// Goes on with what waited for the changes, or shows the window, which says why they
    /// could not be written.
    fn sources_applied(
        &mut self,
        _: &Entity<DataSourcesPanel>,
        applied: &Applied,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kept) = &mut self.data_sources else {
            return;
        };
        let (then, closing) = (std::mem::take(&mut kept.then), kept.closing);
        match applied {
            Applied::Written => {
                for then in then {
                    window.defer(cx, move |window, cx| then(window, cx));
                }
                if closing {
                    self.remove_data_sources(cx);
                }
            }
            Applied::Refused => {
                kept.closing = false;
                window.activate_window();
            }
        }
    }

    fn remove_data_sources(&mut self, cx: &mut Context<Self>) {
        if let Some(kept) = self.data_sources.take() {
            kept.window.close(self.config_dir.as_deref(), cx);
        }
    }
}

/// The buttons of the dialog about unsaved changes. Each closes it.
fn answers(
    windows: &Entity<Windows>,
    can_apply: bool,
    discard: Then,
    then: Then,
) -> impl IntoElement {
    let button = |id: &'static str, label: &'static str| Button::new(id).label(label);
    let windows = windows.clone();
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
                    windows.update(cx, |windows, cx| {
                        windows.apply_data_sources(then.clone(), window, cx);
                    });
                }),
        )
}
