//! How the import dialog looks: the form, the preview or the SQL below it, and the
//! buttons.

use df_core::Format;
use df_core::import::OnError;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tab::{Tab as TabItem, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{ImportRequested, ImportView, Tab};
use crate::data_transfer::{cancel_button, discard_buttons};
use crate::dialog::message;
use crate::form_layout::{check_row, row, script_block};
use crate::preferences;
use crate::transfer::{self, one_line};

const COLUMN_WIDTH: Pixels = px(160.);
/// What a preview's cell has room for, and more.
const CELL_CHARACTERS: usize = 60;
const SKIP: &str = "Skip";
/// Of the rows below the form of a new table, which needs room of its own.
const SHORT_PREVIEW: Pixels = px(176.);
/// Of either tab, so that the dialog does not jump between them.
const TAB_HEIGHT: Pixels = px(204.);

impl Tab {
    const ALL: [Self; 2] = [Self::Data, Self::Sql];

    fn named(self) -> (&'static str, &'static str) {
        match self {
            Self::Data => ("import-data", "Data preview"),
            Self::Sql => ("import-sql", "SQL"),
        }
    }
}

impl ImportView {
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

    /// One of the file's columns: its name, its target in a table that exists, and its
    /// first values.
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
                Some(value) => cell.child(one_line(&value, CELL_CHARACTERS)),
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
                    .child(one_line(name, CELL_CHARACTERS)),
            )
            .children(self.new.is_none().then(|| self.target_menu(ix, cx)))
            .children(cells)
    }

    fn preview(&self, height: Pixels, cx: &mut Context<Self>) -> Div {
        let columns = self.sample.iter().flat_map(|sample| {
            let columns = sample.columns.iter().enumerate();
            columns.map(|(ix, column)| ((ix, column.name.as_str()), &sample.rows))
        });
        let columns: Vec<_> = columns
            .map(|(name, rows)| self.column(name, rows, cx))
            .collect();
        transfer::preview("import-preview", height, columns, cx)
    }

    /// What is below the form: only a new table has SQL to show.
    fn lower_half(&self, cx: &mut Context<Self>) -> Div {
        let Some(new) = &self.new else {
            return self.preview(transfer::PREVIEW_HEIGHT, cx);
        };
        let selected = Tab::ALL.iter().position(|tab| *tab == self.tab);
        let tabs = TabBar::new("import-tabs")
            .underline()
            .small()
            .children(Tab::ALL.map(|tab| {
                let (id, name) = tab.named();
                TabItem::new()
                    .aria_label(name)
                    .child(div().id(id).test_support().child(name))
            }))
            .selected_index(selected.unwrap_or(0))
            .on_click(cx.listener(|this, &ix: &usize, _, cx| {
                if let Some(tab) = Tab::ALL.get(ix) {
                    this.tab = *tab;
                    cx.notify();
                }
            }));
        let shown = match self.tab {
            Tab::Data => self.preview(SHORT_PREVIEW, cx).into_any_element(),
            Tab::Sql => script_block("import-script", new.script(cx), cx).into_any_element(),
        };
        v_flex()
            .gap_2()
            .child(tabs)
            .child(div().h(TAB_HEIGHT).child(shown))
    }

    fn form(&self, cx: &mut Context<Self>) -> Div {
        let built_in = matches!(self.format, Format::Csv | Format::Tsv);
        let header = built_in.then(|| {
            Checkbox::new("import-header")
                .label("Header row")
                .checked(self.header)
                .on_click(cx.listener(|this, &on, window, cx| this.set_header(on, window, cx)))
        });
        let skip = Checkbox::new("import-skip-refused")
            .label("Skip refused rows")
            .checked(self.on_error == OnError::SkipAndReport)
            .on_click(cx.listener(|this, &on, _, cx| {
                let on_error = if on {
                    OnError::SkipAndReport
                } else {
                    OnError::Abort
                };
                this.set_on_error(on_error, cx);
            }));
        let checks = header.into_iter().chain([skip]).map(check_row);
        let checks = h_flex().gap_4().children(checks);
        let view = cx.entity();
        let format = transfer::format_menu(
            "import-format",
            transfer::readable_formats(cx),
            &self.format,
            move |format, window, cx| {
                view.update(cx, |view, cx| view.choose_format(format, window, cx));
            },
        );
        let format = row("Format").child(format);
        let form = v_flex().gap_2();
        match &self.new {
            Some(new) => {
                let problems = new.problems(&new.draft(cx));
                form.children(new.table_rows(&problems, cx))
                    .child(format)
                    .child(checks)
                    .child(new.column_list(problems, cx))
            }
            None => form.child(format).child(checks),
        }
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let action = Button::new("import-run")
            .label("Import")
            .primary()
            .loading(self.running.is_some())
            .disabled(self.running.is_some() || self.reading(cx).is_none())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportRequested)));
        h_flex()
            .justify_end()
            .gap_2()
            .child(cancel_button(cx))
            .child(action)
    }
}

impl Render for ImportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let error = self.error.clone();
        v_flex()
            .gap_3()
            .child(self.form(cx))
            .child(self.lower_half(cx))
            .children(error.map(|error| message("import-error", error, danger)))
            .child(match self.discarding {
                true => discard_buttons(|this: &mut Self| this.discarding = false, cx),
                false => self.buttons(cx),
            })
    }
}
