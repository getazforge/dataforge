//! What the explorer shows while nothing is saved yet: a row per bundled engine,
//! which asks for a new data source of it.

use df_core::connection::{BundledDriver, search_engines};
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::ExplorerPanel;
use crate::engine_icon::large_engine_icon;
use crate::list_row::{list_heading, list_row};

/// An engine's row was clicked.
pub struct AddDataSourceRequested(pub BundledDriver);

impl ExplorerPanel {
    pub(super) fn engine_tiles(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = search_engines("")
            .into_iter()
            .enumerate()
            .map(|(position, driver)| {
                let logo = large_engine_icon(driver.engine, cx);
                let id = ("engine-tile", position);
                list_row(id, logo, driver.display_name(), None, cx).on_click(cx.listener(
                    move |_, _, _, cx| {
                        cx.emit(AddDataSourceRequested(driver));
                    },
                ))
            })
            .collect();
        v_flex()
            .id("engine-tiles")
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .child(list_heading("New data source", cx))
            .children(rows)
    }
}

impl EventEmitter<AddDataSourceRequested> for ExplorerPanel {}
