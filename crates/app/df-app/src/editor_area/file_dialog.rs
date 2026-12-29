//! The question about a tab whose text cannot be saved to its query file: which of the
//! two texts stays.

use df_core::workspace::QueryFileError;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::EditorArea;
use super::files::not_done;
use crate::dialog::message;

/// A button of the dialog, which closes on a click and then does `then`.
fn answer(
    id: &'static str,
    label: &'static str,
    editors: &Entity<EditorArea>,
    then: impl Fn(&mut EditorArea, &mut Window, &mut Context<EditorArea>) + 'static,
) -> Button {
    let editors = editors.clone();
    Button::new(id).label(label).on_click(move |_, window, cx| {
        // The focus the dialog gives back comes first, then `then` moves it.
        window.close_dialog(cx);
        editors.update(cx, |editors, cx| then(editors, window, cx));
    })
}

impl EditorArea {
    /// Shows the tab and asks which text stays, unless saving works by now.
    pub(super) fn resolve(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_file_of(number).is_none() {
            return;
        }
        self.show_console(number, window, cx);
        if let Err(error) = self.save_file(number, cx) {
            self.ask_about_file(number, &error, false, window, cx);
        }
    }

    /// Asks which text stays, or with `closing` whether the tab goes without being saved,
    /// which `error` prevents.
    pub(super) fn ask_about_file(
        &mut self,
        number: u64,
        error: &QueryFileError,
        closing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.open_file_of(number) else {
            return;
        };
        let name = open.file().name();
        let on_disk = self
            .files
            .as_ref()
            .and_then(|store| store.read(open.file()).ok());
        let changed = matches!(error, QueryFileError::Changed(_));
        let title = SharedString::from(match (changed, on_disk.is_some()) {
            (true, true) => format!("{name} changed on disk"),
            (true, false) => format!("{name} is gone from disk"),
            _ => format!("{name} not saved"),
        });
        let why = (!changed).then(|| SharedString::from(error.to_string()));
        let write_label = if changed && on_disk.is_some() {
            "Overwrite"
        } else {
            "Save"
        };
        let editors = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let danger = cx.theme().danger;
            let write = answer("file-write", write_label, &editors, move |this, w, cx| {
                this.write_and_go_on(number, closing, w, cx)
            });
            let discard = answer("file-discard", "Discard", &editors, move |this, w, cx| {
                // Reopening the tab brings the text back, not the file's.
                this.unbind(number, cx);
                this.close_saved(number, w, cx);
            });
            let load = on_disk.clone().map(|text| {
                answer("file-load", "Load file", &editors, move |this, w, cx| {
                    this.take_text(number, text.clone(), w, cx)
                })
            });
            let buttons = h_flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("file-cancel")
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .when(closing, |row| row.child(discard.danger()))
                .when(!closing, |row| row.children(load))
                .child(write.primary());
            dialog
                .title(title.clone())
                .close_button(false)
                .overlay_closable(false)
                // Enter chooses neither: the answer takes a click.
                .on_ok(|_, _, _| false)
                .child(
                    v_flex()
                        .gap_3()
                        .children(why.clone().map(|why| message("file-error", why, danger)))
                        .child(buttons),
                )
        });
    }

    fn write_and_go_on(
        &mut self,
        number: u64,
        closing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.overwrite_file(number, cx) {
            Ok(()) if closing => self.close_saved(number, window, cx),
            Ok(()) => cx.emit(super::FilesChanged),
            Err(error) => not_done("Query file not saved", &error, cx),
        }
    }
}
