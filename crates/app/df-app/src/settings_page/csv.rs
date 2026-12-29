//! The page of the CSV formats: their names, how the selected one is written, and a
//! sample of it.

use df_core::export::{ExportOptions, to_text};
use df_core::settings::CSV_FORMATS;
use df_core::{CsvFormat, Format, Settings};
use df_driver_api::{Column, Row};
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::SettingsPanel;
use crate::form_layout::{check_row, group, line, list_row, row};
use crate::icons::icon_button;
use crate::preferences;

const KEY: &str = "csv_formats";
const LIST_WIDTH: Pixels = px(200.);
const CHARACTER_WIDTH: Pixels = px(64.);
const TEXT_WIDTH: Pixels = px(200.);
/// How a tab is typed.
const TAB: &str = "\\t";

/// What is typed of a format; its header is a checkbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Separator,
    Quote,
    NullText,
}

impl Field {
    const ALL: [Self; 4] = [Self::Name, Self::Separator, Self::Quote, Self::NullText];

    fn id(self) -> &'static str {
        match self {
            Self::Name => "csv-name",
            Self::Separator => "csv-separator",
            Self::Quote => "csv-quote",
            Self::NullText => "csv-null",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Separator => "Separator",
            Self::Quote => "Quote",
            Self::NullText => "NULL text",
        }
    }

    fn of(self, format: &CsvFormat) -> String {
        let character = |c: char| match c {
            '\t' => TAB.to_owned(),
            c => c.to_string(),
        };
        match self {
            Self::Name => format.name.clone(),
            Self::Separator => character(format.separator),
            Self::Quote => character(format.quote),
            Self::NullText => format.null_text.clone(),
        }
    }

    fn set(self, format: &mut CsvFormat, text: &str) -> Result<(), &'static str> {
        match self {
            Self::Name => format.name = text.to_owned(),
            Self::Separator => format.separator = character(text)?,
            Self::Quote => format.quote = character(text)?,
            Self::NullText => format.null_text = text.to_owned(),
        }
        Ok(())
    }
}

fn character(text: &str) -> Result<char, &'static str> {
    let mut characters = text.chars();
    match (characters.next(), characters.next()) {
        _ if text == TAB => Ok('\t'),
        (Some(character), None) => Ok(character),
        _ => Err("One character"),
    }
}

pub(super) struct CsvPage {
    selected: usize,
    inputs: [Entity<InputState>; 4],
    _events: [Subscription; 4],
}

impl CsvPage {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsPanel>) -> Self {
        let inputs = Field::ALL.map(|field| {
            let first = preferences::get(cx).csv_formats.first();
            let text = first.map(|format| field.of(format)).unwrap_or_default();
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        });
        let events = Field::ALL.map(|field| {
            cx.subscribe_in(
                &inputs[field as usize],
                window,
                move |this, input, event, window, cx| match event {
                    InputEvent::Change => {
                        let text = input.read(cx).value();
                        this.typed_format(field, &text, cx);
                    }
                    // What was not taken does not stay as if it were.
                    InputEvent::Blur if this.error_of(KEY).is_some() => {
                        this.select_format(this.csv.selected, window, cx);
                    }
                    _ => {}
                },
            )
        });
        Self {
            selected: 0,
            inputs,
            _events: events,
        }
    }
}

impl SettingsPanel {
    fn typed_format(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        self.edit_format(|format| field.set(format, text), cx);
    }

    fn edit_format(
        &mut self,
        change: impl FnOnce(&mut CsvFormat) -> Result<(), &'static str>,
        cx: &mut Context<Self>,
    ) {
        let mut formats = preferences::get(cx).csv_formats.clone();
        let Some(format) = formats.get_mut(self.csv.selected) else {
            return;
        };
        match change(format) {
            Ok(()) => self.save_formats(formats, cx),
            Err(error) => {
                self.error = Some((KEY, error.into()));
                cx.notify();
            }
        }
    }

    fn save_formats(&mut self, formats: Vec<CsvFormat>, cx: &mut Context<Self>) {
        match serde_json::to_value(formats) {
            Ok(formats) => self.change(KEY, formats, cx),
            Err(error) => self.error = Some((KEY, error.to_string().into())),
        }
    }

    fn select_format(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        let format = preferences::get(cx).csv_formats.get(position).cloned();
        self.csv.selected = position;
        self.error = None;
        for field in Field::ALL {
            let text = format.as_ref().map(|format| field.of(format));
            self.csv.inputs[field as usize].update(cx, |input, cx| {
                input.set_value(text.unwrap_or_default(), window, cx);
            });
        }
        cx.notify();
    }

    fn add_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut formats = preferences::get(cx).csv_formats.clone();
        let name = (1..)
            .map(|number| format!("Format {number}"))
            .find(|name| formats.iter().all(|format| !same_name(&format.name, name)));
        formats.push(CsvFormat {
            name: name.unwrap_or_default(),
            separator: ';',
            quote: '"',
            header: true,
            null_text: String::new(),
        });
        let added = formats.len() - 1;
        self.store_list(formats, added, window, cx);
        self.csv.inputs[Field::Name as usize]
            .focus_handle(cx)
            .focus(window, cx);
    }

    fn remove_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut formats = preferences::get(cx).csv_formats.clone();
        if self.csv.selected < formats.len() {
            formats.remove(self.csv.selected);
            // The one that takes its place, or the new last one.
            let next = self.csv.selected.min(formats.len().saturating_sub(1));
            self.store_list(formats, next, window, cx);
        }
    }

    /// Saves the list, and then shows the format at `next`.
    fn store_list(
        &mut self,
        formats: Vec<CsvFormat>,
        next: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_formats(formats, cx);
        if self.error_of(KEY).is_none() {
            self.select_format(next, window, cx);
        }
    }

    pub(super) fn csv_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let formats = preferences::get(cx).csv_formats.clone();
        let selected = formats.get(self.csv.selected);
        let error = self.error_of(KEY).cloned();
        let error = error.map(|error| line("settings-error", error).text_color(cx.theme().danger));
        group(CSV_FORMATS, cx)
            .p_3()
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(self.format_list(&formats, cx))
                    .children(selected.map(|format| self.format_form(format, cx))),
            )
            .children(error)
            .into_any_element()
    }

    fn format_list(&self, formats: &[CsvFormat], cx: &mut Context<Self>) -> Div {
        let changed = formats != Settings::default().csv_formats;
        let rows = formats.iter().enumerate().map(|(position, format)| {
            let name = SharedString::from(format.name.clone());
            let selected = position == self.csv.selected;
            list_row(("csv-format", position), selected, cx)
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_format(position, window, cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        let tools = h_flex()
            .gap_1()
            .child(
                icon_button("csv-add", IconName::Plus, "Add")
                    .on_click(cx.listener(|this, _, window, cx| this.add_format(window, cx))),
            )
            .child(
                icon_button("csv-remove", IconName::Minus, "Remove")
                    .disabled(formats.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.remove_format(window, cx))),
            )
            .children(changed.then(|| {
                icon_button("reset-csv_formats", IconName::Undo2, "Reset").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.store_list(Settings::default().csv_formats, 0, window, cx);
                    },
                ))
            }));
        v_flex()
            .flex_none()
            .w(LIST_WIDTH)
            .gap_1()
            .child(tools)
            .child(
                v_flex()
                    .border_1()
                    .border_color(cx.theme().border)
                    .children(rows),
            )
    }

    fn format_form(&self, format: &CsvFormat, cx: &mut Context<Self>) -> Div {
        let input = |field: Field| {
            let width = match field {
                Field::Separator | Field::Quote => CHARACTER_WIDTH,
                Field::Name | Field::NullText => TEXT_WIDTH,
            };
            let input = Input::new(&self.csv.inputs[field as usize])
                .small()
                .aria_label(field.label());
            let input = div().id(field.id()).test_support().w(width).child(input);
            row(field.label()).child(input)
        };
        let header = Checkbox::new("csv-header")
            .label("Header row")
            .checked(format.header)
            .on_click(cx.listener(|this, &on: &bool, _, cx| {
                this.edit_format(
                    |format| {
                        format.header = on;
                        Ok(())
                    },
                    cx,
                );
            }));
        let theme = cx.theme();
        let text = sample(format);
        // A tab has no width of its own.
        let lines = text.lines().map(|line| line.replace('\t', "→   "));
        let lines: Vec<_> = lines
            .map(|line| div().child(SharedString::from(line)))
            .collect();
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .children(Field::ALL.map(input))
            .child(check_row(header))
            .child(
                v_flex()
                    .id("csv-sample")
                    .p_2()
                    .border_1()
                    .border_color(theme.border)
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .overflow_x_scroll()
                    .whitespace_nowrap()
                    .children(lines),
            )
    }
}

/// As the core compares the names of two formats.
fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// Rows written as `format` says, with a value it has to quote, a NULL and an empty text.
fn sample(format: &CsvFormat) -> String {
    let columns = ["id", "name", "note"].map(|name| Column {
        name: name.to_owned(),
        type_name: "text".to_owned(),
    });
    let note = format!("one{}two", format.separator);
    let row = |id: &str, name: &str, note: Option<&str>| -> Row {
        vec![Some(id.into()), Some(name.into()), note.map(str::to_owned)]
    };
    let rows = [
        row("1", "Ada", Some(&note)),
        row("2", "Grace", None),
        row("3", "Edsger", Some("")),
    ];
    let options = ExportOptions {
        format: Format::Delimited(format.clone()),
        header: format.header,
    };
    to_text(&columns, &rows, options)
}
