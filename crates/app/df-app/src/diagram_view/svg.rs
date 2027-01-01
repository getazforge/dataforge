//! The whole diagram as the text of an SVG file, with what its cards show on screen.

use df_core::ObjectKind;
use df_core::diagram::{Diagram, Node};
use gpui_kit::component::{ActiveTheme, Colorize};
use gpui_kit::*;

use super::cards::{COMMENT_TEXT, SIDE, TEXT, TITLE_TEXT};
use super::geometry::{
    CARD_WIDTH, COMMENT, HEADER, Layout, NOTE_LINE, NOTE_PADDING, ROW, Row, Shown, contents,
    note_lines,
};
use super::routes::Line;
use super::view::{LABEL_TEXT, line_name};
use crate::explorer::object_icon;

const MARGIN: Pixels = px(24.);
/// About the width of a letter, for a text of size 1: a file does not know its fonts.
const LETTER: f32 = 0.58;
/// Of a card, what the type of a column takes at most.
const TYPE_WIDTH: f32 = 0.6;

pub(super) fn drawing(diagram: &Diagram, layout: &Layout, lines: &[Line], cx: &App) -> String {
    let (nodes, notes) = layout.cards().split_at(diagram.nodes().len());
    let drawn = lines.iter().map(|line| line.bounds());
    let all = layout.cards().iter().copied().chain(drawn);
    let all = all.reduce(|all, one| all.union(&one)).unwrap_or_default();
    let all = all.dilate(MARGIN);
    let place = place(all);
    let lines = lines.iter().map(|one| line(diagram, one));
    let nodes = nodes.iter().zip(diagram.nodes());
    let nodes = nodes.map(|(at, node)| card(node, *at, layout.shown()));
    let notes = notes.iter().zip(diagram.notes());
    let notes = notes.map(|(at, it)| note(&it.text, *at));
    let elements: String = lines.chain(nodes).chain(notes).collect();
    let (left, top) = (f32::from(all.left()), f32::from(all.top()));
    let (width, height) = (f32::from(all.size.width), f32::from(all.size.height));
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="{left} {top} {width} {height}">
<style>{}</style>
<marker id="arrow" viewBox="0 0 8 8" refX="8" refY="4" markerWidth="8" markerHeight="8" markerUnits="userSpaceOnUse" orient="auto"><path d="M0 0L8 4L0 8Z"/></marker>
<rect class="paper" {place}/>
{elements}</svg>
"#,
        style(cx)
    )
}

/// The colours of the screen.
fn style(cx: &App) -> String {
    let theme = cx.theme();
    let on_card = |color: Hsla| theme.popover.blend(color).to_hex();
    let on_paper = |color: Hsla| theme.background.blend(color).to_hex();
    let muted = on_card(theme.muted_foreground);
    let line = on_paper(theme.muted_foreground.opacity(0.7));
    let border = on_card(theme.border);
    let (_, view) = object_icon(&ObjectKind::View, cx);
    format!(
        "text{{font:{TEXT} system-ui,sans-serif;fill:{foreground};white-space:pre}}\
         .paper{{fill:{paper}}}\
         .line{{fill:none;stroke:{line}}}marker{{fill:{line}}}\
         .label{{font-size:{LABEL_TEXT};fill:{muted}}}\
         .body{{fill:{body};stroke:{border}}}.header{{fill:{header}}}.divider{{stroke:{border}}}\
         .view .body{{stroke:{view_border};stroke-dasharray:4 3}}.view .header{{fill:{view_header}}}\
         .title{{font-size:{TITLE_TEXT};font-weight:600}}\
         .key{{font-weight:600;fill:{key}}}.type{{fill:{muted}}}.end{{text-anchor:end}}\
         .comment{{font-size:{COMMENT_TEXT};fill:{muted}}}\
         .note .body{{fill:{note};stroke:{note_border}}}",
        foreground = on_card(theme.foreground),
        paper = theme.background.to_hex(),
        body = theme.popover.to_hex(),
        header = on_card(theme.secondary),
        view_border = on_card(view),
        view_header = on_card(view.opacity(0.15)),
        key = on_card(theme.primary),
        note = on_card(theme.warning.opacity(0.15)),
        note_border = on_card(theme.warning),
    )
}

fn line(diagram: &Diagram, line: &Line) -> String {
    let points = line
        .points
        .map(|at| format!("{},{}", f32::from(at.x), f32::from(at.y)));
    let label = line.label.map(|at| {
        let name = line_name(&diagram.edges()[line.edge]);
        let name = shortened(&name, at.size.width, LABEL_TEXT);
        // Beside the card the line leaves.
        let (x, class) = if at.left() < line.from().x {
            (at.right(), "label end")
        } else {
            (at.left(), "label")
        };
        words(class, x, at.center().y, LABEL_TEXT, &name)
    });
    format!(
        "<polyline class=\"line\" points=\"{}\" marker-end=\"url(#arrow)\"/>{}\n",
        points.join(" "),
        label.unwrap_or_default()
    )
}

/// What does not fit in the card is cut, as an SVG inside another is.
fn card(node: &Node, at: Bounds<Pixels>, shown: Shown) -> String {
    let contents = contents(node, shown);
    let width = CARD_WIDTH - SIDE * 2.;
    let class = if node.kind == ObjectKind::Table {
        "card"
    } else {
        "card view"
    };
    let title = shortened(&node.table, width, TITLE_TEXT);
    let title = words("title", SIDE, HEADER / 2., TITLE_TEXT, &title);
    let comment = contents.comment.map(|text| comment(text, HEADER));
    let divider = contents.divider.map(|top| {
        let (top, right) = (f32::from(top), f32::from(CARD_WIDTH));
        format!(r#"<path class="divider" d="M0 {top}H{right}"/>"#)
    });
    let rows: String = contents.rows.iter().map(row).collect();
    let header = Bounds::new(Point::default(), size(CARD_WIDTH, contents.header));
    format!(
        "<svg class=\"{class}\" {}>{}<rect class=\"header\" {}/>{title}{}{}{rows}</svg>\n",
        place(at),
        body(at),
        place(header.inset(px(1.))),
        comment.unwrap_or_default(),
        divider.unwrap_or_default()
    )
}

fn row(row: &Row<'_>) -> String {
    let width = CARD_WIDTH - SIDE * 2.;
    let middle = row.top + ROW / 2.;
    let of_type = shortened(&row.column.type_name, width * TYPE_WIDTH, TEXT);
    let left = width - TEXT * LETTER * (of_type.chars().count() + 1) as f32;
    let name = shortened(&row.column.name, left, TEXT);
    let class = if row.is_key { "key" } else { "column" };
    let under = row.comment.map(|text| comment(text, row.top + ROW));
    words(class, SIDE, middle, TEXT, &name)
        + &words("type end", CARD_WIDTH - SIDE, middle, TEXT, &of_type)
        + &under.unwrap_or_default()
}

fn comment(text: &str, top: Pixels) -> String {
    let text = shortened(text, CARD_WIDTH - SIDE * 2., COMMENT_TEXT);
    words("comment", SIDE, top + COMMENT / 2., COMMENT_TEXT, &text)
}

fn note(text: &str, at: Bounds<Pixels>) -> String {
    let lines = note_lines(text).into_iter().enumerate();
    let lines = lines.map(|(index, line)| {
        let middle = NOTE_PADDING + NOTE_LINE * (index as f32 + 0.5);
        words("text", NOTE_PADDING, middle, TEXT, &line)
    });
    let lines: String = lines.collect();
    format!(
        "<svg class=\"note\" {}>{}{lines}</svg>\n",
        place(at),
        body(at)
    )
}

/// The background and the border of a card, whole inside it.
fn body(card: Bounds<Pixels>) -> String {
    let inside = Bounds::new(Point::default(), card.size).inset(px(0.5));
    format!(r#"<rect class="body" {} rx="4"/>"#, place(inside))
}

fn place(at: Bounds<Pixels>) -> String {
    let [x, y] = [at.left(), at.top()].map(f32::from);
    let [width, height] = [at.size.width, at.size.height].map(f32::from);
    format!(r#"x="{x}" y="{y}" width="{width}" height="{height}""#)
}

/// A text of this size around the height `middle`.
fn words(class: &str, x: Pixels, middle: Pixels, size: Pixels, text: &str) -> String {
    let (x, y) = (f32::from(x), f32::from(middle + size * 0.35));
    let text = escaped(text);
    format!(r#"<text class="{class}" x="{x}" y="{y}">{text}</text>"#)
}

fn shortened(text: &str, width: Pixels, size: Pixels) -> String {
    let letters = (width / (size * LETTER)).max(1.) as usize;
    if text.chars().count() <= letters {
        return text.to_owned();
    }
    let start: String = text.chars().take(letters - 1).collect();
    start + "…"
}

/// As the text of an XML file, which has no place for control characters.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\u{fffe}' | '\u{ffff}' => {}
            letter if letter.is_control() => escaped.push(' '),
            letter => escaped.push(letter),
        }
    }
    escaped
}
