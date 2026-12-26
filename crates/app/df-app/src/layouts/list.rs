//! The dialog that lists the saved layouts, the current one marked. It changes
//! nothing, and says what was asked of a layout.

use df_core::workspace::{LayoutError, ListedLayout};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::{DialogBody, message};

const LIST_HEIGHT: Pixels = px(320.);

pub enum ListEvent {
    Apply(String),
    Rename(String),
    Delete(String),
}

#[derive(Default)]
pub struct ListView {
    layouts: Vec<ListedLayout>,
    error: Option<SharedString>,
}

impl ListView {
    /// Lists what the store has, or says why it cannot be read.
    pub fn show(&mut self, listed: Result<Vec<ListedLayout>, LayoutError>, cx: &mut Context<Self>) {
        match listed {
            Ok(layouts) => {
                self.layouts = layouts;
                self.error = None;
            }
            Err(error) => {
                self.layouts.clear();
                self.error = Some(error.to_string().into());
            }
        }
        cx.notify();
    }

    fn row(
        &self,
        row: usize,
        layout: &ListedLayout,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = SharedString::from(layout.name.clone());
        let button = |id: &str, label: &'static str, event: fn(String) -> ListEvent| {
            let name = layout.name.clone();
            Button::new(SharedString::from(format!("layout-{id}-{}", layout.name)))
                .label(label)
                .ghost()
                .small()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event(name.clone()))))
        };
        let apply = button("apply", "Apply", ListEvent::Apply);
        let rename = button("rename", "Rename", ListEvent::Rename);
        let delete = button("delete", "Delete", ListEvent::Delete);
        let mark = div()
            .w_4()
            .flex_none()
            .children(layout.current.then(|| Icon::new(IconName::Check)));
        h_flex()
            .id(("layout", row))
            .test_support()
            .role(Role::ListItem)
            .aria_label(name.clone())
            .aria_selected(layout.current)
            .gap_2()
            .child(mark)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(apply)
            .child(rename)
            .child(delete)
    }
}

impl EventEmitter<ListEvent> for ListView {}

impl DialogBody for ListView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn is_running(&self) -> bool {
        false
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }
}

impl Render for ListView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let rows: Vec<_> = self
            .layouts
            .iter()
            .enumerate()
            .map(|(row, layout)| self.row(row, layout, cx))
            .collect();
        let empty = rows.is_empty() && self.error.is_none();
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("layout-list")
                    .max_h(LIST_HEIGHT)
                    .overflow_y_scroll()
                    .children(rows),
            )
            .children(empty.then(|| {
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("No saved layouts")
            }))
            .children(
                self.error
                    .clone()
                    .map(|error| message("layout-list-error", error, danger)),
            )
            .child(
                h_flex().justify_end().child(
                    Button::new("layout-close")
                        .label("Close")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}
