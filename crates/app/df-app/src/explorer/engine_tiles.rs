//! What the explorer shows while nothing is saved yet: a tile per bundled engine,
//! which asks for a new data source of it.

use df_core::connection::{BundledDriver, search_engines};
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::*;

use super::ExplorerPanel;

const TILE_WIDTH: Pixels = px(140.);
const TILE_HEIGHT: Pixels = px(56.);

/// An engine tile was clicked.
pub struct AddDataSourceRequested(pub BundledDriver);

impl ExplorerPanel {
    pub(super) fn engine_tiles(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = search_engines("")
            .into_iter()
            .enumerate()
            .map(|(position, driver)| {
                Button::new(("engine-tile", position))
                    .outline()
                    .w(TILE_WIDTH)
                    .h(TILE_HEIGHT)
                    .label(driver.display_name())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(AddDataSourceRequested(driver));
                    }))
            });
        h_flex()
            .id("engine-tiles")
            .size_full()
            .flex_wrap()
            .content_start()
            .justify_center()
            .gap_2()
            .p_2()
            .overflow_y_scroll()
            .children(tiles)
    }
}

impl EventEmitter<AddDataSourceRequested> for ExplorerPanel {}
