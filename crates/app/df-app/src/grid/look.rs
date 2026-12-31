//! How the settings have the cells drawn. The values themselves stay as the server sent
//! them: they are what is edited, copied and exported.

use std::borrow::Cow;

use df_core::Settings;
use df_core::settings::{DateFormat, Density, NumberFormat};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::GridPanel;
use super::column::{Holds, SAMPLE, columns};
use super::delegate::{GridDelegate, Source};
use crate::preferences;
use crate::visible::visible;

/// The font size the heights of the rows are for.
const FONT_SIZE: f32 = 13.;
const ROW: f32 = 26.;
const COMPACT_ROW: f32 = 22.;

/// What the settings change in the text of the cells, and so in the columns' widths.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Look {
    pub null_text: SharedString,
    pub font_size: f32,
    dates: DateFormat,
    numbers: NumberFormat,
    max_bytes: usize,
}

impl Look {
    pub fn of(settings: &Settings) -> Self {
        Self {
            null_text: settings.null_text.clone().into(),
            font_size: settings.grid_font_size as f32,
            dates: settings.date_format,
            numbers: settings.number_format,
            max_bytes: settings.max_cell_bytes as usize,
        }
    }

    /// Whether a cell has room for all of `value`, on its one line.
    pub fn shows_whole(&self, value: &str) -> bool {
        value.len() <= self.max_bytes && !value.contains(['\n', '\r'])
    }

    /// What a cell has room for of a value: its first line, as far as the settings let
    /// it go, marked when there is more, and with nothing in it hidden.
    pub fn line<'a>(&self, value: &'a str, holds: Holds) -> Cow<'a, str> {
        let line = value.lines().next().unwrap_or_default();
        let shown = match holds {
            Holds::Time => self.dates.show(line),
            Holds::Number => self.numbers.show(line),
            _ => line.into(),
        };
        let end = shown.floor_char_boundary(self.max_bytes);
        if line.len() < value.len() || end < shown.len() {
            format!("{} …", visible(&shown[..end])).into()
        } else {
            visible(&shown).into_owned().into()
        }
    }
}

/// `element` in the font of the cells.
pub(super) fn in_cell_font<E: Styled>(element: E, cx: &App) -> E {
    let settings = preferences::get(cx);
    let font = match settings.grid_font.trim() {
        "" => cx.theme().mono_font_family.clone(),
        name => name.to_owned().into(),
    };
    element
        .font_family(font)
        .text_size(px(settings.grid_font_size as f32))
}

/// The height of a row, which grows with the font of its cells. A smaller font leaves it,
/// for the row numbers have a font of their own.
pub(super) fn row_height(settings: &Settings) -> Pixels {
    let height = match settings.density {
        Density::Comfortable => ROW,
        Density::Compact => COMPACT_ROW,
    };
    let scale = (settings.grid_font_size as f32 / FONT_SIZE).max(1.);
    px((height * scale).round())
}

impl GridDelegate {
    /// Draws the cells as `look` says, in columns as wide as that takes.
    fn draw_as(&mut self, look: Look, cx: &mut Context<TableState<Self>>) -> bool {
        cx.notify();
        if self.look == look {
            return false;
        }
        self.look = look;
        let first = self.visible.start;
        let rows: Vec<_> = match &self.source {
            Source::Empty => Vec::new(),
            Source::Table(pages) => (first..first + SAMPLE as u64)
                .filter_map(|row| pages.row(row))
                .collect(),
            Source::Result(rows) => rows.iter().collect(),
        };
        self.columns = columns(&self.schema, rows.into_iter(), &self.look);
        true
    }
}

impl GridPanel {
    pub(super) fn follow_settings(&mut self, cx: &mut Context<Self>) {
        let look = Look::of(preferences::get(cx));
        self.table.update(cx, |state, cx| {
            if state.delegate_mut().draw_as(look, cx) {
                state.refresh(cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use df_core::Settings;
    use df_core::settings::{DateFormat, Density, NumberFormat};
    use gpui_kit::px;

    use super::{Holds, Look, row_height};

    fn look(change: impl FnOnce(&mut Settings)) -> Look {
        let mut settings = Settings::default();
        change(&mut settings);
        Look::of(&settings)
    }

    #[test]
    fn a_long_value_is_cut_between_characters() {
        let look = look(|settings| settings.max_cell_bytes = 16);
        for (value, line) in [
            ("0123456789abcdef", "0123456789abcdef"),
            ("0123456789abcdefg", "0123456789abcdef …"),
            // The ñ is the 16th and 17th bytes.
            ("0123456789abcdeñ", "0123456789abcde …"),
            ("one\ntwo", "one …"),
            ("a\u{202e}b", "a\\u{202e}b"),
            ("", ""),
        ] {
            assert_eq!(look.line(value, Holds::Text), line);
        }
    }

    #[test]
    fn only_dates_and_numbers_are_written_as_the_settings_say() {
        let look = look(|settings| {
            settings.date_format = DateFormat::DayFirst;
            settings.number_format = NumberFormat::Comma;
        });
        for (value, holds, line) in [
            ("2026-12-31", Holds::Time, "31/12/2026"),
            ("2026-12-31", Holds::Text, "2026-12-31"),
            ("1234.5", Holds::Number, "1,234.5"),
            ("1234.5", Holds::Text, "1234.5"),
        ] {
            assert_eq!(look.line(value, holds), line);
        }
    }

    #[test]
    fn rows_grow_with_the_font_and_shrink_only_with_the_density() {
        for (font_size, density, height) in [
            (13, Density::Comfortable, 26.),
            (13, Density::Compact, 22.),
            (26, Density::Comfortable, 52.),
            (8, Density::Compact, 22.),
        ] {
            let settings = Settings {
                grid_font_size: font_size,
                density,
                ..Settings::default()
            };
            assert_eq!(row_height(&settings), px(height));
        }
    }
}
