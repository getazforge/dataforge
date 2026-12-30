//! The pieces of the "Edit table" dialog: the inputs of a column's row and the list
//! they are in.

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, IconName, Sizable, h_flex, v_flex};
use gpui_kit::*;

/// The widths of the two column headings and of the inputs under them.
const NAME_WIDTH: Pixels = px(180.);
const TYPE_WIDTH: Pixels = px(200.);

/// The name and type of one column row.
pub(super) struct ColumnInputs {
    /// Tells a row apart from the others after one is removed.
    pub id: usize,
    pub name: Entity<InputState>,
    pub data_type: Entity<InputState>,
}

impl ColumnInputs {
    pub fn new(id: usize, name: &str, data_type: &str, window: &mut Window, cx: &mut App) -> Self {
        let mut input = |value: &str| {
            let value = value.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        Self {
            id,
            name: input(name),
            data_type: input(data_type),
        }
    }

    /// The row's start; the dialog adds its own controls after the inputs.
    pub fn row(&self, disabled: bool) -> Div {
        let input = |key: &'static str, label: &'static str, state, width| {
            div()
                .id((key, self.id))
                .test_support()
                .w(width)
                .child(Input::new(state).aria_label(label).disabled(disabled))
        };
        h_flex()
            .gap_2()
            .child(input("column-name", "Column name", &self.name, NAME_WIDTH))
            .child(input("column-type", "Type", &self.data_type, TYPE_WIDTH))
    }
}

/// The rows under their headings. `scroll` is the list's own, so that an added row can
/// be brought into view.
pub(super) fn column_list(
    id: &'static str,
    scroll: &ScrollHandle,
    rows: Vec<impl IntoElement>,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .child(div().w(NAME_WIDTH).child("Column"))
                .child(div().w(TYPE_WIDTH).child("Type")),
        )
        .child(
            v_flex()
                .id(id)
                .max_h(px(240.))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .gap_2()
                .children(rows),
        )
}

pub(super) fn add_column_button(disabled: bool) -> Button {
    Button::new("add-column")
        .small()
        .icon(IconName::Plus)
        .label("Add column")
        .disabled(disabled)
}
