//! What the import, export, dump and restore dialogs share: the choice of a format and the preview.

use std::rc::Rc;

use df_core::dump::DumpFormat;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::PREVIEW_ROWS;
use crate::visible::visible;

/// Room for the rows, kept while they are read so that the dialog does not jump.
pub const PREVIEW_HEIGHT: Pixels = px(296.);
/// More than the preview has room for.
const LINE_CHARACTERS: usize = 500;
const LINES: usize = 1_000;

/// The one of `formats` that is `chosen`, and the others under it.
pub fn format_menu<F: Clone + PartialEq + 'static>(
    id: &'static str,
    formats: Vec<(SharedString, F)>,
    chosen: &F,
    choose: impl Fn(F, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = formats.iter().find(|(_, format)| format == chosen);
    let label = name.map_or_else(SharedString::default, |(name, _)| name.clone());
    let choose = Rc::new(choose);
    Button::new(id)
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            formats
                .iter()
                .fold(menu.scrollable(true), |menu, (name, format)| {
                    let (choose, format) = (choose.clone(), format.clone());
                    let item = PopupMenuItem::new(name.clone());
                    menu.item(item.on_click(move |_, window, cx| {
                        choose(format.clone(), window, cx);
                    }))
                })
        })
        .into_any_element()
}

/// [`format_menu`] of a dump's formats.
pub fn dump_format_menu(
    id: &'static str,
    chosen: DumpFormat,
    choose: impl Fn(DumpFormat, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let formats = vec![
        ("Plain SQL".into(), DumpFormat::Plain),
        ("Custom".into(), DumpFormat::Custom),
    ];
    format_menu(id, formats, &chosen, choose)
}

/// The frame `rows` scroll in.
pub fn preview(
    id: &'static str,
    height: Pixels,
    rows: impl IntoIterator<Item = Div>,
    cx: &App,
) -> Div {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("First {PREVIEW_ROWS} rows")),
        )
        .child(
            h_flex()
                .id(id)
                .h(height)
                .p_2()
                .border_1()
                .border_color(cx.theme().border)
                .items_start()
                .gap_2()
                .text_sm()
                .overflow_scroll()
                .children(rows),
        )
}

/// The first `characters` of `value`, its line breaks shown as a sign.
pub fn one_line(value: &str, characters: usize) -> SharedString {
    let start: String = value.chars().take(characters).collect();
    let start = start.replace("\r\n", "↵").replace(['\n', '\r'], "↵");
    visible(&start).into_owned().into()
}

/// The lines of a file as they are shown, as far as a preview goes.
pub fn preview_lines(text: &str) -> Vec<SharedString> {
    let lines = text.lines().take(LINES);
    lines
        .map(|line| {
            // A tab has no width of its own.
            let line = one_line(line, LINE_CHARACTERS).replace('\t', "→   ");
            line.into()
        })
        .collect()
}
