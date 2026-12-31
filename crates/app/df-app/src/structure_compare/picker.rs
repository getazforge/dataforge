//! The dialog that asks which schema to compare another one with.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::data_transfer::dialog_buttons;
use crate::dialog::{DialogBody, open_dialog};
use crate::form_layout::row;

type Picked = Box<dyn Fn(String, &mut App)>;

struct TargetPicker {
    origin: String,
    others: Vec<String>,
    /// The position in `others` of the one chosen.
    target: usize,
    picked: Picked,
}

/// Asks for one of `others` to compare `origin` with, and hands it to `picked`.
pub fn pick_target(
    origin: String,
    others: Vec<String>,
    picked: impl Fn(String, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| TargetPicker {
        origin,
        others,
        target: 0,
        picked: Box::new(picked),
    });
    open_dialog("Compare structure".into(), &view, window, cx);
}

impl DialogBody for TargetPicker {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }
}

impl TargetPicker {
    fn target(&self) -> Option<&String> {
        self.others.get(self.target)
    }

    fn menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (picker, others) = (cx.entity(), self.others.clone());
        Button::new("compare-target")
            .label(self.target().cloned().unwrap_or_default())
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let others = others.iter().enumerate();
                others.fold(menu.scrollable(true), |menu, (ix, schema)| {
                    let picker = picker.clone();
                    let item = PopupMenuItem::new(schema.clone());
                    menu.item(item.on_click(move |_, _, cx| {
                        picker.update(cx, |picker, cx| {
                            picker.target = ix;
                            cx.notify();
                        });
                    }))
                })
            })
    }
}

impl Render for TargetPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(row("Origin").child(self.origin.clone()))
            .child(row("Target").child(self.menu(cx)))
            .child(dialog_buttons(
                Button::new("compare-start").primary().label("Compare"),
                self.target().is_some(),
                |this: &mut Self, _, cx| {
                    if let Some(target) = this.target() {
                        (this.picked)(target.clone(), cx);
                    }
                },
                cx,
            ))
    }
}
