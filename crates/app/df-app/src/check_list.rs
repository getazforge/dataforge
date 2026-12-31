//! What a popover that chooses several names holds: a search field over a checkbox for
//! each.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

const WIDTH: Pixels = px(260.);
const LIST_HEIGHT: Pixels = px(320.);

/// `all` over the boxes of `names` that have what is typed in `search`; `tool` is beside
/// the field.
pub fn check_list(
    search: &Entity<InputState>,
    tool: Option<Button>,
    all: Option<Checkbox>,
    names: impl IntoIterator<Item = (String, Checkbox)>,
    cx: &App,
) -> Div {
    let query = search.read(cx).value().trim().to_lowercase();
    let found = names
        .into_iter()
        .filter(|(name, _)| name.to_lowercase().contains(&query))
        .map(|(_, checkbox)| checkbox);
    let field = Input::new(search)
        .small()
        .prefix(Icon::new(IconName::Search).xsmall())
        .aria_label("Search");
    v_flex()
        .w(WIDTH)
        .gap_2()
        .child(
            h_flex()
                .gap_1()
                .child(div().flex_1().min_w_0().child(field))
                .children(tool),
        )
        .children(all)
        .child(
            v_flex()
                .id("names")
                .max_h(LIST_HEIGHT)
                .gap_1p5()
                .overflow_y_scroll()
                .children(found),
        )
}
