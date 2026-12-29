//! A row of the tree: guides down to its depth, a chevron when it opens, an icon for what
//! it is, its name and, muted, how many objects it holds or what a column's type is.

use df_core::ObjectKind;
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::TreeEntry;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::model::{Kind, PartKind};
use super::{Connection, ExplorerPanel};
use crate::engine_icon::engine_icon;
use crate::source_label;
use crate::theme::row_height;

const HEIGHT: Pixels = px(22.);
/// What each level is moved in by; the chevron takes as much.
const STEP: Pixels = px(16.);
/// How much of the data source's colour is behind its row.
const TINT: f32 = 0.14;

/// What a row says of its node.
pub(super) struct Shown {
    pub kind: Kind,
    engine: Engine,
    connection: Connection,
    /// Why the source is not connected, if it should be.
    failure: Option<SharedString>,
}

impl Shown {
    /// `None` for a row that is of no data source.
    pub fn of(explorer: &Entity<ExplorerPanel>, id: &str, cx: &App) -> Option<Self> {
        let (root, id) = explorer.read(cx).located(id)?;
        Some(Self {
            kind: root.model.kind(&id),
            engine: root.backend.engine(),
            connection: root.connection,
            failure: root.failure().map(|why| why.to_owned().into()),
        })
    }

    /// The state of the source, on its root alone.
    fn state(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        if self.kind != Kind::Source {
            return None;
        }
        let name = SharedString::from(self.connection.name());
        let text = self.failure.clone().unwrap_or(name);
        let tooltip = text.clone();
        Some(
            div()
                .id("source-state")
                .test_support()
                .role(Role::Label)
                .aria_label(text)
                .flex_none()
                .p_1()
                .child(self.connection.dot(cx))
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
        )
    }
}

/// `open` runs on a click right of the chevron, in place of expanding the node. `badge`
/// goes after the name.
pub(super) fn row(
    ix: usize,
    entry: &TreeEntry,
    shown: Option<Shown>,
    open: Option<impl Fn(&mut App) + 'static>,
    badge: Option<impl IntoElement>,
    cx: &App,
) -> ListItem {
    let theme = cx.theme();
    let item = entry.item();
    let state = shown.as_ref().and_then(|shown| shown.state(cx));
    let (kind, engine) = match &shown {
        Some(shown) => (&shown.kind, Some(shown.engine)),
        None => (&Kind::Waiting, None),
    };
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
    let note = match kind {
        Kind::Part(part) if !part.note.is_empty() => Some(part.note.clone()),
        _ if kind.counts_children() => Some(item.children.len().to_string().into()),
        _ => None,
    };
    let name = h_flex()
        .id(item.id.clone())
        .test_support()
        .min_w_0()
        .items_baseline()
        .gap_1p5()
        .text_color(color)
        .child(div().flex_none().child(item.label.clone()))
        .children(note.map(|note| {
            div()
                .truncate()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(note)
        }));
    // Only the root is a data source.
    let (tint, environment) = match kind {
        Kind::Source => (
            source_label::color_of(&item.label, cx),
            source_label::of(&item.label, cx).environment,
        ),
        _ => (None, None),
    };
    let content = h_flex()
        .id("content")
        .flex_1()
        .min_w_0()
        .h_full()
        .children(
            engine
                .and_then(|engine| icon(kind, engine, cx))
                .map(|icon| {
                    // As wide as the engine's logo, so the names of a level line up.
                    h_flex()
                        .flex_none()
                        .w(STEP)
                        .mr_1p5()
                        .justify_center()
                        .child(icon)
                }),
        )
        .child(name)
        .children(state)
        .children(badge.map(|badge| div().flex_none().ml_1p5().child(badge)))
        .children(environment.map(|environment| {
            div()
                .ml_1p5()
                .child(source_label::environment_tag(environment))
        }))
        .when_some(open, |content, open| {
            content.on_click(move |_, _, cx| {
                // The tree would expand the node too.
                cx.stop_propagation();
                open(cx);
            })
        });
    let height = row_height(HEIGHT, cx);
    ListItem::new(ix).h(height).p_0().text_sm().child(
        h_flex()
            .h(height)
            .when_some(tint, |row, tint| row.bg(tint.opacity(TINT)))
            .px_1()
            .whitespace_nowrap()
            .children(guides)
            .child(
                h_flex()
                    .flex_none()
                    .w(STEP)
                    .justify_center()
                    .children(chevron),
            )
            .child(content),
    )
}

/// The icon of a kind of object, wherever the app lists objects.
pub(crate) fn object_icon(kind: &ObjectKind, cx: &App) -> (IconName, Hsla) {
    let theme = cx.theme();
    match kind {
        ObjectKind::Schema => (IconName::Layers, theme.primary),
        ObjectKind::View => (IconName::ScanEye, theme.success),
        ObjectKind::MaterializedView => (IconName::TableProperties, theme.success),
        ObjectKind::Routine => (IconName::SquareFunction, theme.warning),
        ObjectKind::Table | ObjectKind::Partition { .. } => (IconName::Table2, theme.info),
    }
}

fn icon(kind: &Kind, engine: Engine, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let (name, color) = match kind {
        Kind::Source => return Some(engine_icon(engine, cx).into_any_element()),
        Kind::Waiting | Kind::Failed => return None,
        Kind::Database => (IconName::Database, theme.info),
        Kind::Folder => (IconName::Folder, muted),
        Kind::Object(kind) => object_icon(kind, cx),
        Kind::Part(part) => match part.kind {
            PartKind::Column { primary: true } | PartKind::Key { primary: true } => {
                (IconName::KeyRound, theme.warning)
            }
            PartKind::Column { primary: false } => (IconName::Columns3, muted),
            PartKind::Key { primary: false } => (IconName::KeyRound, muted),
            PartKind::ForeignKey => (IconName::Link2, theme.info),
            PartKind::Index => (IconName::ListOrdered, theme.primary),
        },
    };
    Some(Icon::new(name).small().text_color(color).into_any_element())
}
