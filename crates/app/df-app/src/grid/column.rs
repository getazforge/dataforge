//! A column as the grid draws it: an icon for what it holds, its side and its width.

use df_driver_api::{Column as CoreColumn, Row};
use gpui_kit::assets::IconName;
use gpui_kit::component::table::Column;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::delegate::GridDelegate;
use super::look::Look;
use crate::visible::visible;

/// On each side of a cell's text and of a column's name.
pub(super) const PADDING: Pixels = px(8.);
/// Of a character of the cells' font at its usual size, and of a column's name.
const CHARACTER: f32 = 7.9;
const FONT_SIZE: f32 = 13.;
/// The icon before a column's name, with the space after it.
const ICON: f32 = 20.;
pub(super) const MIN_WIDTH: f32 = 72.;
const MAX_WIDTH: f32 = 320.;
/// Rows whose values decide a column's width.
pub(super) const SAMPLE: usize = 100;

/// What a column's type holds, over the names every engine gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holds {
    Number,
    Text,
    Time,
    Flag,
    Document,
    Bytes,
    /// An enum, a typed array or another type of the server's own.
    Other,
}

impl Holds {
    pub fn of(type_name: &str) -> Self {
        let name = type_name.to_lowercase();
        let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
        if name.ends_with("[]") {
            Self::Other
        } else if name.contains("blob")
            || name.contains("binary")
            || starts(&["bytea", "bindata", "image", "rowversion"])
        {
            Self::Bytes
        } else if name.contains("char")
            || name.contains("text")
            || starts(&["name", "uuid", "uniqueidentifier", "string"])
        {
            Self::Text
        // Before the numbers: an interval starts as an int does.
        } else if starts(&["date", "time", "interval", "smalldatetime", "year"]) {
            Self::Time
        } else if starts(&["bool", "bit"]) {
            Self::Flag
        } else if starts(&["json", "xml", "hstore"]) || matches!(name.as_str(), "array" | "object")
        {
            Self::Document
        } else if starts(&[
            "int",
            "long",
            "bigint",
            "smallint",
            "tinyint",
            "mediumint",
            "numeric",
            "decimal",
            "float",
            "double",
            "real",
            "money",
            "smallmoney",
            "oid",
        ]) {
            Self::Number
        } else {
            Self::Other
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Number => IconName::Hash,
            Self::Text => IconName::Type,
            Self::Time => IconName::CalendarClock,
            Self::Flag => IconName::ToggleLeft,
            Self::Document => IconName::Braces,
            Self::Bytes => IconName::Binary,
            Self::Other => IconName::Tag,
        }
    }
}

/// The table's columns, each as wide as its name and the values of the first `rows`.
pub(super) fn columns<'a>(
    columns: &[CoreColumn],
    rows: impl Iterator<Item = &'a Row> + Clone,
    look: &Look,
) -> Vec<Column> {
    columns
        .iter()
        .enumerate()
        .map(|(ix, column)| {
            // The cells pad themselves, so that a pending one is coloured to its edges.
            let holds = Holds::of(&column.type_name);
            let values = rows.clone().take(SAMPLE).filter_map(|row| row.get(ix));
            let longest = values.map(|value| match value {
                Some(value) => look.line(value, holds).chars().count(),
                None => look.null_text.chars().count(),
            });
            let width = needed_width(&column.name, longest.max().unwrap_or_default(), look);
            let shown = Column::new(format!("c{ix}"), visible(&column.name).into_owned())
                .p_0()
                .width(width.clamp(px(MIN_WIDTH), px(MAX_WIDTH)));
            match holds {
                Holds::Number => shown.text_right(),
                _ => shown,
            }
        })
        .collect()
}

/// What a column called `name` takes to show cells of `longest` characters whole.
pub(super) fn needed_width(name: &str, longest: usize, look: &Look) -> Pixels {
    let name = name.chars().count() as f32 * CHARACTER + ICON;
    let text = name.max(longest as f32 * CHARACTER * look.font_size / FONT_SIZE);
    px((text + 2. * f32::from(PADDING)).ceil())
}

/// The column's icon and name; its type shows on hover.
pub(super) fn heading(ix: usize, delegate: &GridDelegate, cx: &App) -> Option<Stateful<Div>> {
    let column = delegate.schema.get(ix)?;
    let theme = cx.theme();
    let (icon, color) = if delegate.key.contains(&column.name) {
        (IconName::KeyRound, theme.primary)
    } else {
        (Holds::of(&column.type_name).icon(), theme.muted_foreground)
    };
    let type_name = SharedString::from(column.type_name.clone());
    let heading = h_flex()
        .id(("heading", ix))
        .size_full()
        .gap_1p5()
        .px(PADDING)
        .text_sm()
        .text_color(theme.foreground)
        .child(Icon::new(icon).xsmall().text_color(color))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(visible(&column.name).into_owned()),
        )
        // It would cover the menu.
        .when(delegate.header_menu.is_none(), |this| {
            this.tooltip(move |window, cx| {
                let type_name = type_name.clone();
                Tooltip::element(move |_, _| {
                    let text = type_name.clone();
                    div().id("column-type").test_support().child(text)
                })
                .build(window, cx)
            })
        });
    Some(heading)
}

#[cfg(test)]
mod tests {
    use df_core::Settings;
    use df_driver_api::Column as CoreColumn;
    use gpui_kit::px;

    use super::{Holds, MAX_WIDTH, MIN_WIDTH, columns};
    use crate::grid::look::Look;

    #[test]
    fn types_are_told_apart_by_the_names_of_every_engine() {
        for (names, holds) in [
            (
                &["int4", "bigint unsigned", "numeric(10,2)", "MONEY"][..],
                Holds::Number,
            ),
            (
                &["varchar(80)", "bpchar", "nvarchar", "longtext", "uuid"],
                Holds::Text,
            ),
            (
                &["timestamptz", "datetime2", "interval", "DATE"],
                Holds::Time,
            ),
            (&["bool", "bit"], Holds::Flag),
            (&["jsonb", "xml"], Holds::Document),
            (&["bytea", "varbinary(16)", "longblob"], Holds::Bytes),
            (&["order_status", "int4[]", "point"], Holds::Other),
        ] {
            for name in names {
                assert_eq!(Holds::of(name), holds, "{name}");
            }
        }
    }

    #[test]
    fn a_column_is_as_wide_as_what_it_shows_within_limits() {
        let named = |name: &str| CoreColumn {
            name: name.into(),
            type_name: "text".into(),
        };
        let row = vec![
            Some("1".into()),
            Some("x".repeat(20)),
            Some("x".repeat(900)),
        ];
        let schema = [named("id"), named("note"), named("body")];

        let widths = columns(&schema, [row].iter(), &Look::of(&Settings::default()))
            .iter()
            .map(|c| c.width)
            .collect::<Vec<_>>();

        assert_eq!(widths[0], px(MIN_WIDTH));
        assert!(widths[1] > px(20. * 7.) && widths[1] < px(MAX_WIDTH));
        assert_eq!(widths[2], px(MAX_WIDTH));
    }
}
