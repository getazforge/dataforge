//! The content of the "Export" dialog: the format and its options, the file, and the first
//! rows as they are going to be written. It runs nothing.

use std::path::PathBuf;

use df_core::workspace::{ExportChoice, FieldChoice};
use df_core::{CsvFormat, Format};
use df_driver_api::RowSet;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::export::{Destination, ExportSource};
use super::{closing_button, dialog_buttons, discard_buttons};
use crate::dialog::{DialogBody, message};
use crate::form_layout::{check_row, line, row};
use crate::transfer::{PathField, PathFor, Place, Transfer};
use crate::{project_store, transfer};

const NULL_WIDTH: Pixels = px(200.);

type Run = Box<dyn Fn(ExportSource, Format, Destination, &mut App)>;

pub(super) struct ExportView {
    source: ExportSource,
    /// As it is offered.
    format: Format,
    /// The same with the options chosen here, when it is delimited text.
    fields: Option<CsvFormat>,
    pub(super) null_text: Entity<InputState>,
    pub(super) file: Entity<PathField>,
    file_input: Entity<InputState>,
    rows: Option<RowSet>,
    pub(super) preview: Vec<SharedString>,
    error: Option<SharedString>,
    /// What the dialog opened with.
    first: (Format, PathBuf),
    /// Asking whether to lose what was changed.
    discarding: bool,
    run: Run,
    _reading: Task<()>,
    _changed: [Subscription; 2],
}

impl ExportView {
    pub fn new(
        source: ExportSource,
        run: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (format, fields) = last_choice(&source, cx);
        let nulls = fields.as_ref().map(|fields| fields.null_text.clone());
        let null_text =
            cx.new(|cx| InputState::new(window, cx).default_value(nulls.unwrap_or_default()));
        let path = transfer::proposed_file(source.name(), format.extension());
        let path_for = PathFor::NewFile(Transfer::Export);
        let file = cx.new(|cx| PathField::new("export-path", "File", path_for, &path, window, cx));
        let changed = [
            cx.subscribe(&null_text, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    this.set_fields(|fields| fields.null_text = text, cx);
                }
            }),
            cx.observe(&file, |_, _, cx| cx.notify()),
        ];
        let rows = source.first_rows(cx);
        let reading = cx.spawn(async move |this, cx| {
            let rows = rows.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match rows {
                    Ok(rows) => this.rows = Some(rows),
                    Err(error) => this.error = Some(error.into()),
                }
                this.write_preview(cx);
            });
        });
        let mut view = Self {
            source,
            format,
            fields,
            null_text,
            file_input: file.read(cx).input().clone(),
            file,
            rows: None,
            preview: Vec::new(),
            error: None,
            first: (Format::Csv, path),
            discarding: false,
            run,
            _reading: reading,
            _changed: changed,
        };
        view.first.0 = view.chosen();
        view
    }

    /// The format with its options.
    fn chosen(&self) -> Format {
        match &self.fields {
            Some(fields) => Format::Delimited(fields.clone()),
            None => self.format.clone(),
        }
    }

    /// Takes `format` with its own options, and gives the file its extension.
    pub fn choose_format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) = (self.format.extension(), format.extension());
        self.file.update(cx, |file, cx| {
            file.change_extension(from, to, window, cx);
        });
        self.fields = format.delimited(true);
        self.format = format;
        let nulls = self.fields.as_ref().map(|fields| fields.null_text.clone());
        self.null_text.update(cx, |input, cx| {
            input.set_value(nulls.unwrap_or_default(), window, cx);
        });
        self.write_preview(cx);
    }

    fn set_fields(&mut self, change: impl FnOnce(&mut CsvFormat), cx: &mut Context<Self>) {
        if let Some(fields) = &mut self.fields {
            change(fields);
        }
        self.write_preview(cx);
    }

    /// Why the format cannot be written as it is described.
    fn invalid(&self) -> Option<SharedString> {
        let checked = self.fields.as_ref()?.check();
        checked.err().map(|error| error.to_string().into())
    }

    fn write_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(rows) = self.rows.as_ref().filter(|_| self.invalid().is_none()) {
            let text = self.source.text_of(rows, self.chosen());
            self.preview = transfer::preview_lines(&text);
        }
        cx.notify();
    }

    /// Remembers the choices for the next time, and answers with them.
    fn go(&self, to: Destination, cx: &mut Context<Self>) {
        let formats = transfer::formats(self.source.engine(), cx);
        let named = formats.iter().find(|(_, format)| *format == self.format);
        if let Some((name, _)) = named {
            let choice = ExportChoice {
                format: name.to_string(),
                fields: self.fields.as_ref().map(|fields| FieldChoice {
                    header: fields.header,
                    null_text: fields.null_text.clone(),
                }),
            };
            project_store::write(cx, |store, project| store.save_export(project, &choice));
        }
        (self.run)(self.source.clone(), self.chosen(), to, cx);
    }

    fn form(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.entity();
        let format = transfer::format_menu(
            "export-format",
            transfer::formats(self.source.engine(), cx),
            &self.format,
            move |format, window, cx| {
                view.update(cx, |view, cx| view.choose_format(format, window, cx));
            },
        );
        let danger = cx.theme().danger;
        let header = self.fields.as_ref().map(|fields| {
            check_row(
                Checkbox::new("export-header")
                    .label("Header row")
                    .checked(fields.header)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.set_fields(|fields| fields.header = on, cx);
                    })),
            )
        });
        let null_text = self.fields.as_ref().map(|_| {
            let input = Input::new(&self.null_text).small().aria_label("NULL text");
            let input = div().id("export-null").test_support().child(input);
            let error = self.invalid();
            row("NULL text")
                .child(input.w(NULL_WIDTH))
                .children(error.map(|error| message("export-null-error", error, danger)))
        });
        v_flex()
            .gap_2()
            .child(row("Source").child(line("export-source", self.source.label().into())))
            .child(row("Format").child(format))
            .children(header)
            .children(null_text)
            .child(row("File").child(self.file.clone()))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let valid = self.invalid().is_none();
        let action = Button::new("export-run");
        let file = self.file.read(cx);
        let usable = file.is_usable();
        let action = match file.place() {
            Place::Taken => action.label("Replace file").danger(),
            _ => action.label("Export").primary(),
        };
        h_flex()
            .justify_between()
            .child(closing_button(
                Button::new("export-copy").label("Copy"),
                valid,
                |this: &mut Self, _, cx| this.go(Destination::Clipboard, cx),
                cx,
            ))
            .child(dialog_buttons(
                action,
                valid && usable,
                |this: &mut Self, _, cx| {
                    let path = this.file.read(cx).path(cx);
                    this.go(Destination::File(path), cx);
                },
                cx,
            ))
    }
}

/// The format and options of the last export, or CSV.
fn last_choice(source: &ExportSource, cx: &App) -> (Format, Option<CsvFormat>) {
    let last = project_store::read(cx, |store, project| store.load_export(project));
    let offered = transfer::formats(source.engine(), cx);
    let found = last.and_then(|last| {
        let mut offered = offered.into_iter();
        let (_, format) = offered.find(|(name, _)| *name == last.format)?;
        Some((format, last.fields))
    });
    let (format, chosen) = found.unwrap_or((Format::Csv, None));
    let mut fields = format.delimited(true);
    if let (Some(fields), Some(chosen)) = (&mut fields, chosen) {
        fields.header = chosen.header;
        fields.null_text = chosen.null_text;
    }
    (format, fields)
}

impl DialogBody for ExportView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        Some(&self.file_input)
    }

    /// With something changed the first Escape asks, and another goes back to it.
    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        let (format, path) = &self.first;
        if *format == self.chosen() && *path == self.file.read(cx).path(cx) {
            return true;
        }
        self.discarding = !self.discarding;
        cx.notify();
        false
    }

    fn width() -> Option<Pixels> {
        Some(px(720.))
    }
}

impl Render for ExportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let danger = theme.danger;
        let text = v_flex()
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .whitespace_nowrap()
            .children(self.preview.iter().map(|line| div().child(line.clone())));
        let error = self.error.clone();
        v_flex()
            .gap_3()
            .child(self.form(cx))
            .child(transfer::preview(
                "export-preview",
                transfer::PREVIEW_HEIGHT,
                [text],
                cx,
            ))
            .children(error.map(|error| message("export-error", error, danger)))
            .child(match self.discarding {
                true => discard_buttons(|this: &mut Self| this.discarding = false, cx),
                false => self.buttons(cx),
            })
    }
}
