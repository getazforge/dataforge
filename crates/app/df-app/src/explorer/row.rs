//! A row of the tree: guides down to its depth, a chevron when it opens, an icon for what
//! it is, its name and, muted, how many objects it holds or what a column's type is.

use df_core::ObjectKind;
use df_core::connection::Exposure;
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::TreeEntry;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::bookmarks::{BOOKMARKS, Target};
use super::folders::folder_path;
use super::model::{Kind, PartKind};
use super::roots::Root;
use super::{Connection, ExplorerPanel, documentation, folders, schema_chooser};
use crate::engine_icon::engine_icon;
use crate::exposure_mark;
use crate::source_label;
use crate::theme::row_height;

const HEIGHT: Pixels = px(22.);
/// What each level is moved in by; the chevron takes as much.
const STEP: Pixels = px(16.);
/// How much of the data source's colour is behind its row.
const TINT: f32 = 0.14;

/// What a row says of its node.
struct Shown {
    kind: Kind,
    /// After its name.
    note: Option<SharedString>,
    /// `None` for what is of no source.
    source: Option<OfSource>,
}

struct OfSource {
    engine: Engine,
    connection: Connection,
    /// Why the source is not connected, if it should be.
    failure: Option<SharedString>,
    exposure: Option<Exposure>,
}

impl Shown {
    fn of(explorer: &ExplorerPanel, id: &str) -> Self {
        if folder_path(id).is_some() {
            return Self::outside(Kind::Folder);
        }
        if id == BOOKMARKS {
            return Self::outside(Kind::Bookmarks);
        }
        if let Some(target) = explorer.bookmarked(id) {
            let root = explorer.root(target.source());
            let (kind, note) = match target {
                Target::Source(_) => (Kind::Source, None),
                Target::Object(node) => {
                    let source = root.map(|root| root.backend.source_name());
                    let place = format!("{} [{}]", node.schema, source.unwrap_or_default());
                    (Kind::Object(node.kind.clone()), Some(place.into()))
                }
            };
            return Self {
                kind,
                note,
                source: root.map(OfSource::of),
            };
        }
        let Some((root, id)) = explorer.located(id) else {
            return Self::outside(Kind::Waiting);
        };
        let kind = root.model.kind(&id);
        Self {
            note: match &kind {
                Kind::Part(part) if !part.note.is_empty() => Some(part.note.clone()),
                _ => None,
            },
            kind,
            source: Some(OfSource::of(root)),
        }
    }

    fn outside(kind: Kind) -> Self {
        Self {
            kind,
            note: None,
            source: None,
        }
    }
}

impl OfSource {
    fn of(root: &Root) -> Self {
        Self {
            engine: root.backend.engine(),
            connection: root.connection,
            failure: root.failure().map(|why| why.to_owned().into()),
            exposure: root.backend.exposure(),
        }
    }

    fn state(&self, cx: &App) -> impl IntoElement + use<> {
        let name = SharedString::from(self.connection.name());
        let text = self.failure.clone().unwrap_or(name);
        let tooltip = text.clone();
        div()
            .id("source-state")
            .test_support()
            .role(Role::Label)
            .aria_label(text)
            .flex_none()
            .p_1()
            .child(self.connection.dot(cx))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
    }
}

pub(super) fn row(
    ix: usize,
    entry: &TreeEntry,
    panel: &Entity<ExplorerPanel>,
    cx: &App,
) -> ListItem {
    let theme = cx.theme();
    let item = entry.item();
    let explorer = panel.read(cx);
    let Shown { kind, note, source } = Shown::of(explorer, &item.id);
    let kind = &kind;
    let bookmarked = explorer.bookmarked(&item.id).is_some();
    // Of a source alone.
    let state = source.as_ref().filter(|_| *kind == Kind::Source);
    // The weaker exposure is left to the data source's form.
    let exposed = state
        .and_then(|source| source.exposure)
        .filter(|exposure| *exposure == Exposure::NotEncrypted)
        .map(|exposure| exposure_mark::mark(exposure, cx));
    let state = state.map(|source| source.state(cx));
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
    let count = || item.children.len().to_string().into();
    let note = note.or_else(|| kind.counts_children().then(count));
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
    let name = documentation::card(name, &item.id, explorer.node(&item.id), panel, cx);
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
            icon(kind, source.map(|source| source.engine), cx).map(|icon| {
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
        .children(exposed)
        .children(state)
        .children(
            schema_chooser::badge(panel, &item.id, cx)
                .map(|badge| div().flex_none().ml_1p5().child(badge)),
        )
        .children(environment.map(|environment| {
            div()
                .ml_1p5()
                .child(source_label::environment_tag(environment))
        }))
        .when(kind.opens() || bookmarked, |content| {
            let (panel, id) = (panel.downgrade(), item.id.clone());
            content.on_click(move |_, window, cx| {
                // The tree would expand the node too.
                cx.stop_propagation();
                // The explorer is gone only while the window closes.
                let _ = panel.update(cx, |this, cx| this.open(ix, &id, window, cx));
            })
        });
    let schema = explorer
        .node(&item.id)
        .filter(|node| node.kind == ObjectKind::Schema && !bookmarked);
    let paired = schema.is_some_and(|node| explorer.is_paired(node));
    let content = content.when(schema.is_some(), |content| {
        let (panel, id) = (panel.downgrade(), item.id.clone());
        content.on_click(move |event, _, cx| {
            if event.modifiers().secondary(cx) {
                // The tree would select it alone.
                cx.stop_propagation();
                // The explorer is gone only while the window closes.
                let _ = panel.update(cx, |this, cx| this.select_beside(ix, &id, cx));
            }
        })
    });
    let content = folders::drags(content, item, panel, cx);
    let height = row_height(HEIGHT, cx);
    ListItem::new(ix).h(height).p_0().text_sm().child(
        h_flex()
            .h(height)
            .when_some(tint, |row, tint| row.bg(tint.opacity(TINT)))
            .when(paired, |row| row.bg(theme.list_active))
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

fn icon(kind: &Kind, engine: Option<Engine>, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let (name, color) = match kind {
        Kind::Source => return Some(engine_icon(engine?, cx).into_any_element()),
        Kind::Waiting | Kind::Failed => return None,
        Kind::Database => (IconName::Database, theme.info),
        Kind::Folder => (IconName::Folder, muted),
        Kind::Bookmarks => (IconName::Bookmark, theme.warning),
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
