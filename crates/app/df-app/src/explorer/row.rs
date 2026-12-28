//! A row of the tree: guides down to its depth, a chevron when it opens, an icon for what
//! it is, its name and how many objects it holds.

use df_core::ObjectKind;
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::TreeEntry;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::*;

use super::model::Kind;
use crate::icons::engine_badge;

const HEIGHT: Pixels = px(22.);
/// What each level is moved in by; the chevron takes as much.
const STEP: Pixels = px(16.);

pub(super) fn row(ix: usize, entry: &TreeEntry, kind: &Kind, engine: Engine, cx: &App) -> ListItem {
    let theme = cx.theme();
    let item = entry.item();
    let guides = (0..entry.depth()).map(|_| {
        div().flex_none().w(STEP).h_full().child(
            div()
                .ml_2()
                .h_full()
                .border_l_1()
                .border_color(theme.border),
        )
    });
    let chevron = entry.is_folder().then(|| {
        Icon::new(if entry.is_expanded() {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        })
        .xsmall()
        .text_color(theme.muted_foreground)
    });
    let color = match kind {
        Kind::Waiting => theme.muted_foreground,
        Kind::Failed => theme.danger,
        _ => theme.foreground,
    };
    let count = kind
        .counts_children()
        .then(|| item.children.len().to_string());
    let name = h_flex()
        .id(item.id.clone())
        .test_support()
        .gap_1p5()
        .text_color(color)
        .child(item.label.clone())
        .children(count.map(|count| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(count)
        }));
    ListItem::new(ix).h(HEIGHT).py_0().px_1().text_sm().child(
        h_flex()
            .h(HEIGHT)
            .whitespace_nowrap()
            .children(guides)
            .child(
                h_flex()
                    .flex_none()
                    .w(STEP)
                    .justify_center()
                    .children(chevron),
            )
            .children(icon(kind, engine, cx).map(|icon| div().flex_none().mr_1p5().child(icon)))
            .child(name),
    )
}

fn icon(kind: &Kind, engine: Engine, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let (name, color) = match kind {
        Kind::Source => return Some(engine_badge(engine, cx).into_any_element()),
        Kind::Waiting | Kind::Failed => return None,
        Kind::Folder => (IconName::Folder, theme.muted_foreground),
        Kind::Object(kind) => match kind {
            ObjectKind::Schema => (IconName::Layers, theme.primary),
            ObjectKind::View => (IconName::ScanEye, theme.success),
            ObjectKind::MaterializedView => (IconName::TableProperties, theme.success),
            ObjectKind::Routine => (IconName::SquareFunction, theme.warning),
            _ => (IconName::Table2, theme.info),
        },
    };
    Some(Icon::new(name).small().text_color(color).into_any_element())
}
