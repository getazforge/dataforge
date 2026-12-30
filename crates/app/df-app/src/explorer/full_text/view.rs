//! How the search looks: the text over the tables, each with the rows found in it.

use df_core::grid::full_text::TextHit;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::{FullText, State, Table};
use crate::icons::icon_button;
use crate::output::log::first_line;
use crate::theme::row_height;

const LIST_HEIGHT: Pixels = px(380.);
const ROW: Pixels = px(24.);
/// As wide as a checkbox, so that what was found lines up with its table's name.
const INDENT: Pixels = px(24.);
/// What is read of a value on its row.
const VALUE_CHARS: usize = 200;

impl FullText {
    /// A row for each table, and under it one for each hit: `(table, hit)`.
    fn rows(&self) -> Vec<(usize, Option<usize>)> {
        let tables = self.tables.iter().enumerate();
        tables
            .flat_map(|(ix, table)| {
                let hits = table.hits().len();
                let hits = (0..hits).map(move |hit| (ix, Some(hit)));
                std::iter::once((ix, None)).chain(hits)
            })
            .collect()
    }

    fn fields(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let field = Input::new(&self.text)
            .prefix(Icon::new(IconName::Search).small())
            .aria_label("Text");
        let match_case = icon_button("search-case", IconName::CaseSensitive, "Match case")
            .selected(self.match_case)
            .on_click(cx.listener(|this, _, _, cx| {
                this.match_case = !this.match_case;
                cx.notify();
            }));
        let run = if self.search.is_some() {
            Button::new("search-stop")
                .label("Stop")
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        } else {
            Button::new("search-start")
                .label("Search")
                .primary()
                .disabled(!self.can_start(cx))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        };
        h_flex()
            .gap_2()
            .child(div().flex_1().min_w_0().child(field))
            .child(match_case)
            .child(run)
    }

    fn all(&self, cx: &mut Context<Self>) -> Option<Checkbox> {
        if self.tables.len() < 2 {
            return None;
        }
        let chosen = self.tables.iter().filter(|table| table.chosen).count();
        let every = chosen == self.tables.len();
        let all = Checkbox::new("search-all")
            .label("All tables")
            .checked(every)
            .indeterminate(!every && chosen > 0)
            .on_change(cx.listener(move |this, _, _, cx| {
                for table in &mut this.tables {
                    table.chosen = !every;
                }
                cx.notify();
            }));
        Some(all)
    }

    fn table_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let table = &self.tables[ix];
        let theme = cx.theme();
        let (color, text) = match &table.state {
            State::Failed(error) => (theme.danger, error.clone()),
            _ => (theme.muted_foreground, table.count().into()),
        };
        let searching = matches!(table.state, State::Searching);
        let chosen = Checkbox::new(("search-table", ix))
            .label(table.name.clone())
            .checked(table.chosen)
            .on_change(cx.listener(move |this, chosen: &bool, _, cx| {
                this.tables[ix].chosen = *chosen;
                cx.notify();
            }));
        h_flex()
            .h(row_height(ROW, cx))
            .gap_2()
            .child(chosen)
            .children(searching.then(|| Spinner::new().xsmall()))
            .child(
                div()
                    .id(("search-state", ix))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(text.clone())
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(color)
                    .child(text),
            )
            .into_any_element()
    }

    fn hit_row(&self, row: usize, ix: usize, hit: &TextHit, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let value: String = first_line(&hit.value).chars().take(VALUE_CHARS).collect();
        let hovered = theme.list_hover;
        h_flex()
            .id(("search-hit", row))
            .test_support()
            .role(Role::ListItem)
            .aria_label(format!("{}: {value}", hit.column))
            .h(row_height(ROW, cx))
            .pl(INDENT)
            .gap_2()
            .text_sm()
            .rounded_sm()
            .hover(move |style| style.bg(hovered))
            .child(
                div()
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child(hit.column.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(theme.mono_font_family.clone())
                    .child(value),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open(ix, cx)))
            .into_any_element()
    }
}

impl Table {
    fn hits(&self) -> &[TextHit] {
        match &self.state {
            State::Searched(Some(found)) => &found.hits,
            _ => &[],
        }
    }

    /// How many rows were found, once it was searched.
    fn count(&self) -> String {
        match &self.state {
            State::Searched(Some(found)) => {
                let more = if found.has_more { "+" } else { "" };
                format!("{}{more}", found.hits.len())
            }
            State::Searched(None) => "0".to_owned(),
            _ => String::new(),
        }
    }
}

impl Render for FullText {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        let list = uniform_list(
            "search-tables",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let shown = range.filter_map(|row| Some((row, *rows.get(row)?)));
                let shown: Vec<_> = shown.collect();
                shown
                    .into_iter()
                    .filter_map(|(row, (ix, hit))| match hit {
                        None => Some(this.table_row(ix, cx)),
                        Some(hit) => {
                            let hit = this.tables.get(ix)?.hits().get(hit)?.clone();
                            Some(this.hit_row(row, ix, &hit, cx))
                        }
                    })
                    .collect()
            }),
        );
        v_flex()
            .gap_3()
            .child(self.fields(cx))
            .children(self.all(cx))
            .child(list.h(LIST_HEIGHT))
    }
}
