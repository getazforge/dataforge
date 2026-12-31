//! What only a DDL data source has: its files, the schema they are mapped to, and the
//! question its removal asks.

use std::path::PathBuf;

use df_core::connection::SavedProfile;
use df_core::{DdlMapping, DdlSource};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{Sizable, WindowExt, h_flex};
use gpui_kit::*;

use super::DataSourcesPanel;
use super::form::Field;
use crate::form_layout::{line, row};
use crate::icons::icon_button;

/// The entry of the mapping's dropdown that maps to nothing.
const UNMAPPED: &str = "None";
/// The schema a new mapping proposes.
const SCHEMA: &str = "public";

pub type MappingChoice = Entity<SelectState<Vec<SharedString>>>;

impl DataSourcesPanel {
    pub(super) fn ddl_rows(&self, ddl: &DdlSource, cx: &mut Context<Self>) -> Vec<Div> {
        let mut rows: Vec<Div> = ddl
            .files
            .iter()
            .enumerate()
            .map(|(position, path)| self.file_row(position, path.display().to_string(), cx))
            .collect();
        let add = Button::new("source-add-files")
            .outline()
            .small()
            .label("Add files")
            .on_click(cx.listener(|this, _, window, cx| this.add_files(window, cx)));
        rows.push(row("Files").child(add));
        let select = Select::new(&self.mapping)
            .small()
            .accessibility_label("Mapped to");
        let choice = div()
            .id("source-mapping")
            .test_support()
            .flex_1()
            .child(select);
        rows.push(row("Mapped to").child(choice));
        if let Some(saved) = self.shown_source()
            && !ddl.mappings.is_empty()
        {
            let engine = saved.profile.config.engine;
            rows.push(self.labelled(Field::DdlSchema, engine, false, cx));
        }
        rows
    }

    fn file_row(&self, position: usize, path: String, cx: &mut Context<Self>) -> Div {
        let remove = icon_button(
            SharedString::from(format!("source-remove-file-{position}")),
            IconName::Minus,
            "Remove",
        )
        .xsmall()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.edit_ddl(cx, |ddl| {
                ddl.files.remove(position);
            });
        }));
        row("").child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    line("source-file", path.into())
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(remove),
        )
    }

    /// Fills the mapping's dropdown with the live data sources and shows the mapped one.
    pub(super) fn show_mapping(
        &mut self,
        saved: &SavedProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Ok(session), Some(ddl)) = (&self.session, &saved.profile.ddl) else {
            return;
        };
        let live = session.editor.sources().filter_map(|(_, other)| {
            let profile = &other.profile;
            (profile.ddl.is_none() && profile.config.engine == saved.profile.config.engine)
                .then(|| SharedString::from(profile.config.name.clone()))
        });
        let names: Vec<_> = std::iter::once(UNMAPPED.into()).chain(live).collect();
        let mapped = ddl.mappings.first().map_or_else(
            || UNMAPPED.into(),
            |mapping| SharedString::from(mapping.data_source.clone()),
        );
        self.mapping.update(cx, |choice, cx| {
            choice.set_items(names, window, cx);
            choice.set_selected_value(&mapped, window, cx);
        });
    }

    pub(super) fn choose_mapping(
        &mut self,
        _: &MappingChoice,
        event: &SelectEvent<Vec<SharedString>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(name)) = event else {
            return;
        };
        let data_source = name.to_string();
        self.edit_ddl(cx, |ddl| {
            let schema = ddl.mappings.first().map(|mapping| mapping.schema.clone());
            ddl.mappings.clear();
            if data_source != UNMAPPED {
                ddl.mappings.push(DdlMapping {
                    data_source,
                    schema: schema.unwrap_or_else(|| SCHEMA.to_owned()),
                });
            }
        });
        // The schema's field shows what the mapping now says.
        self.select(self.selected, window, cx);
    }

    fn add_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked_for = self.selected;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen: Result<Vec<PathBuf>, String> = match chosen.await {
                Ok(Ok(Some(paths))) => Ok(paths),
                Ok(Err(error)) => Err(error.to_string()),
                Ok(Ok(None)) | Err(_) => return,
            };
            // The window may be gone, or show another data source.
            let _ = this.update_in(cx, |this, _, cx| match chosen {
                Ok(paths) if this.selected == asked_for => {
                    this.edit_ddl(cx, |ddl| {
                        for path in paths {
                            if !ddl.files.contains(&path) {
                                ddl.files.push(path);
                            }
                        }
                    });
                }
                Ok(_) => {}
                Err(error) => {
                    this.failure = Some(error.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn edit_ddl(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut DdlSource)) {
        self.edit(|saved| {
            if let Some(ddl) = &mut saved.profile.ddl {
                change(ddl);
            }
        });
        cx.notify();
    }

    /// Removes the selected data source, asking first when it is a mapped DDL one.
    pub(super) fn ask_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.session.as_ref().ok().and_then(|session| {
            self.selected
                .and_then(|id| session.editor.removal_confirmation(id))
        });
        let Some(question) = question else {
            return self.delete(window, cx);
        };
        let panel = cx.entity().downgrade();
        let asked_for = self.selected;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let panel = panel.clone();
            alert.title(question.clone()).button_props(
                DialogButtonProps::default()
                    .ok_text("Delete")
                    .ok_variant(ButtonVariant::Danger)
                    .show_cancel(true)
                    .on_ok(move |_, window, cx| {
                        // Nothing to delete once the window is gone.
                        let _ = panel.update(cx, |this, cx| {
                            if this.selected == asked_for {
                                this.delete(window, cx);
                            }
                        });
                        true
                    }),
            )
        });
    }
}
