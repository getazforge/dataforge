//! A row of the files: a guide down to its depth, a chevron when it opens, an icon and its
//! name, spaced as the explorer's rows are.

use std::collections::HashMap;

use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::TreeEntry;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{FilesPanel, attached};
use crate::engine_icon::engine_icon;
use crate::theme::row_height;

const HEIGHT: Pixels = px(22.);
/// What each level is moved in by; the chevron takes as much.
const STEP: Pixels = px(16.);

/// A data source's folder has the logo of its engine among `engines`, or a folder's icon
/// when that is not saved any more. A double click on a file opens it.
pub(super) fn row(
    ix: usize,
    entry: &TreeEntry,
    engines: &HashMap<String, Engine>,
    panel: &WeakEntity<FilesPanel>,
    cx: &App,
) -> ListItem {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let item = entry.item();
    let guides = (0..entry.depth()).map(|_| {
        let line = div().ml_2().h_full().border_l_1();
        div()
            .flex_none()
            .w(STEP)
            .h_full()
            .child(line.border_color(theme.border))
    });
    let on_disk = attached::folder_of(&item.id).is_some();
    // An empty folder of the disk has nothing to open, and is still a folder.
    let folder = on_disk || entry.is_folder();
    let chevron = entry.is_folder().then(|| {
        let icon = if entry.is_expanded() {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        Icon::new(icon).xsmall().text_color(muted)
    });
    let engine = engines
        .get(item.label.as_ref())
        .filter(|_| folder && !on_disk)
        .copied();
    let icon = match engine {
        Some(engine) => engine_icon(engine, cx),
        None if folder => Icon::new(IconName::Folder).small().text_color(muted),
        None => Icon::new(IconName::FileCode).small().text_color(theme.info),
    };
    let column = || h_flex().flex_none().w(STEP).justify_center();
    let content = h_flex()
        .id(item.id.clone())
        .test_support()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap_1p5()
        .child(column().child(icon))
        .child(div().min_w_0().truncate().child(item.label.clone()))
        .when(!folder, |content| {
            let (panel, id) = (panel.clone(), item.id.clone());
            content.on_click(move |event, window, cx| {
                if event.click_count() != 2 {
                    return;
                }
                // The panel is gone only while the window closes.
                let _ = panel.update(cx, |panel, cx| {
                    if let Some(file) = panel.file(&id).cloned() {
                        panel.open(&file, window, cx);
                    }
                });
            })
        });
    let height = row_height(HEIGHT, cx);
    ListItem::new(ix).h(height).p_0().text_sm().child(
        h_flex()
            .h(height)
            .px_1()
            .whitespace_nowrap()
            .children(guides)
            .child(column().children(chevron))
            .child(content),
    )
}
