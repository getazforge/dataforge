//! The content of the "Import" dialog: how the file is read, its first rows, and which
//! column of the table takes each of the file's. It runs nothing.

use std::path::PathBuf;

use df_core::Format;
use df_core::import::Sample;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::data_transfer::{TableAt, dialog_buttons};
use crate::dialog::{DialogBody, message};
use crate::visible::visible;
use crate::{preferences, transfer};

const COLUMN_WIDTH: Pixels = px(160.);
/// Kept while the rows are read, so that the dialog does not jump.
const PREVIEW_HEIGHT: Pixels = px(260.);
/// What a preview's cell has room for, and more.
const CELL_CHARACTERS: usize = 60;
const SKIP: &str = "Skip";

type Run = Box<dyn Fn(PathBuf, &TableAt, Reading, &mut Window, &mut App)>;

/// How the file is read, once it is decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reading {
    pub format: Format,
    pub header: bool,
    /// The table's column for each of the file's.
    pub columns: Vec<Option<String>>,
}

pub(super) struct ImportView {
    path: PathBuf,
    into: TableAt,
    format: Format,
    /// Of CSV and TSV: a described format has its own.
    header: bool,
    /// The table's columns, once read.
    targets: Vec<String>,
    sample: Option<Sample>,
    /// The table's column for each of the sample's.
    columns: Vec<Option<String>>,
    error: Option<SharedString>,
    run: Run,
    _reading_table: Task<()>,
    reading_file: Task<()>,
}

impl ImportView {
    pub fn new(path: PathBuf, into: TableAt, run: Run, cx: &mut Context<Self>) -> Self {
        let TableAt { source, table } = &into;
        let details = source.table_details(&table.schema, &table.table);
        let reading_table = cx.spawn(async move |this, cx| {
            let details = details.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match details {
                    Ok(details) => {
                        let columns = details.columns.into_iter();
                        this.targets = columns.map(|column| column.name).collect();
                        this.match_columns();
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        });
        let mut view = Self {
            format: Format::of_path(&path).unwrap_or(Format::Csv),
            path,
            into,
            header: true,
            targets: Vec::new(),
            sample: None,
            columns: Vec::new(),
            error: None,
            run,
            _reading_table: reading_table,
            reading_file: Task::ready(()),
        };
        view.read_file(cx);
        view
    }

    fn read_file(&mut self, cx: &mut Context<Self>) {
        self.sample = None;
        self.columns.clear();
        let path = self.path.clone();
        let sample = self
            .into
            .source
            .sample_file(path, self.format.clone(), self.header);
        self.reading_file = cx.spawn(async move |this, cx| {
            let sample = sample.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                match sample {
                    Ok(sample) => {
                        this.sample = Some(sample);
                        this.match_columns();
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    pub fn choose_format(&mut self, format: Format, cx: &mut Context<Self>) {
        self.format = format;
        self.error = None;
        self.read_file(cx);
    }

    pub fn set_header(&mut self, header: bool, cx: &mut Context<Self>) {
        self.header = header;
        self.error = None;
        self.read_file(cx);
    }

    /// Whether the file names its columns.
    fn is_named(&self) -> bool {
        match &self.format {
            Format::Delimited(format) => format.header,
            Format::Csv | Format::Tsv => self.header,
            _ => true,
        }
    }

    /// Pairs the columns once both sides are there: by name, or by position when the file
    /// has no names.
    fn match_columns(&mut self) {
        let Some(sample) = self.sample.as_ref().filter(|_| !self.targets.is_empty()) else {
            return;
        };
        let found: Vec<Option<String>> = if self.is_named() {
            let names = sample.columns.iter();
            names.map(|name| same_name(name, &self.targets)).collect()
        } else {
            let positions = 0..sample.columns.len();
            positions.map(|ix| self.targets.get(ix).cloned()).collect()
        };
        self.columns = vec![None; found.len()];
        for (ix, target) in found.into_iter().enumerate() {
            // A name the file repeats goes to the first.
            if !self.columns.contains(&target) {
                self.columns[ix] = target;
            }
        }
    }

    /// Sends the file's column `ix` to `target`, which no other column fills then.
    pub fn choose_target(&mut self, ix: usize, target: Option<String>, cx: &mut Context<Self>) {
        for column in &mut self.columns {
            if *column == target {
                *column = None;
            }
        }
        if let Some(column) = self.columns.get_mut(ix) {
            *column = target;
        }
        cx.notify();
    }

    /// `None` until some column has a target.
    pub fn reading(&self) -> Option<Reading> {
        self.columns.iter().any(Option::is_some).then(|| Reading {
            format: self.format.clone(),
            header: self.header,
            columns: self.columns.clone(),
        })
    }

    fn format_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let formats = transfer::readable_formats(cx);
        let chosen = formats.iter().find(|(_, format)| *format == self.format);
        let label = chosen.map_or_else(SharedString::default, |(name, _)| name.clone());
        let view = cx.entity();
        Button::new("import-format")
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                formats
                    .iter()
                    .fold(menu.scrollable(true), |menu, (name, format)| {
                        let (view, format) = (view.clone(), format.clone());
                        let item = PopupMenuItem::new(name.clone());
                        menu.item(item.on_click(move |_, _, cx| {
                            view.update(cx, |view, cx| view.choose_format(format.clone(), cx));
                        }))
                    })
            })
    }

    fn target_menu(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.columns.get(ix).cloned().flatten();
        let targets = self.targets.clone();
        let view = cx.entity();
        let label = chosen.clone().unwrap_or_else(|| SKIP.to_owned());
        Button::new(("import-target", ix))
            .label(label)
            .small()
            .w_full()
            .when(chosen.is_none(), ButtonVariants::ghost)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let choices = std::iter::once(None).chain(targets.iter().cloned().map(Some));
                choices.fold(menu.scrollable(true), |menu, target| {
                    let view = view.clone();
                    let name = target.clone().unwrap_or_else(|| SKIP.to_owned());
                    let item = PopupMenuItem::new(name);
                    menu.item(item.on_click(move |_, _, cx| {
                        view.update(cx, |view, cx| view.choose_target(ix, target.clone(), cx));
                    }))
                })
            })
    }

    /// One of the file's columns: its name, its target and its first values.
    fn column(
        &self,
        (ix, name): (usize, &str),
        rows: &[Vec<Option<String>>],
        cx: &mut Context<Self>,
    ) -> Div {
        let null = SharedString::from(preferences::get(cx).null_text.clone());
        let muted = cx.theme().muted_foreground;
        let cells = rows.iter().map(|row| {
            let cell = div().truncate();
            match row.get(ix).cloned().flatten() {
                Some(value) => cell.child(one_line(&value)),
                None => cell.text_color(muted).child(null.clone()),
            }
        });
        v_flex()
            .w(COLUMN_WIDTH)
            .flex_none()
            .gap_1()
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(one_line(name)),
            )
            .child(self.target_menu(ix, cx))
            .children(cells)
    }

    fn preview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let columns = self.sample.iter().flat_map(|sample| {
            let names = sample.columns.iter().map(String::as_str).enumerate();
            names.map(|name| (name, &sample.rows))
        });
        let columns: Vec<_> = columns
            .map(|(name, rows)| self.column(name, rows, cx))
            .collect();
        h_flex()
            .id("import-preview")
            .h(PREVIEW_HEIGHT)
            .items_start()
            .gap_2()
            .text_sm()
            .overflow_scroll()
            .children(columns)
    }
}

/// The one of `targets` called `name`, or called so but for its case.
fn same_name(name: &str, targets: &[String]) -> Option<String> {
    let exact = targets.iter().find(|target| *target == name);
    let lower = name.to_lowercase();
    let same = || targets.iter().find(|target| target.to_lowercase() == lower);
    exact.or_else(same).cloned()
}

/// The start of `value`, its line breaks shown as a sign.
fn one_line(value: &str) -> SharedString {
    let start: String = value.chars().take(CELL_CHARACTERS).collect();
    let start = start.replace("\r\n", "↵").replace(['\n', '\r'], "↵");
    visible(&start).into_owned().into()
}

impl DialogBody for ImportView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn width() -> Option<Pixels> {
        Some(px(720.))
    }
}

impl Render for ImportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.reading().is_some();
        let built_in = matches!(self.format, Format::Csv | Format::Tsv);
        let header = built_in.then(|| {
            Checkbox::new("import-header")
                .label("Header row")
                .checked(self.header)
                .on_click(cx.listener(|this, &on, _, cx| this.set_header(on, cx)))
        });
        let danger = cx.theme().danger;
        let error = self.error.clone();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(self.format_menu(cx))
                    .children(header),
            )
            .child(self.preview(cx))
            .children(error.map(|error| message("import-error", error, danger)))
            .child(dialog_buttons(
                Button::new("import-run").label("Import").primary(),
                ready,
                |this: &mut Self, window, cx| {
                    if let Some(reading) = this.reading() {
                        (this.run)(this.path.clone(), &this.into, reading, window, cx);
                    }
                },
                cx,
            ))
    }
}
