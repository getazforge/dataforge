//! The "+" above the tree: the engine picker of the data sources tab, in a popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::Popover;
use gpui_kit::*;

use super::{AddDataSourceRequested, ExplorerPanel};
use crate::data_sources::{EnginePicker, PICKER_WIDTH, PickerEvent};
use crate::icons::icon_button;

pub(super) struct Open {
    picker: Entity<EnginePicker>,
    _events: Subscription,
}

impl ExplorerPanel {
    pub(super) fn new_data_source(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let picker = self.picker.as_ref().map(|open| open.picker.clone());
        let popover = Popover::new("explorer-engines")
            .p_0()
            .trigger(icon_button(
                "explorer-add",
                IconName::Plus,
                "New data source",
            ))
            .open(picker.is_some())
            .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                this.picker = open.then(|| Self::open_picker(window, cx));
                cx.notify();
            }));
        match picker {
            Some(picker) => {
                popover.content(move |_, _, _| div().w(PICKER_WIDTH).child(picker.clone()))
            }
            None => popover,
        }
    }

    fn open_picker(window: &mut Window, cx: &mut Context<Self>) -> Open {
        let picker = cx.new(|cx| EnginePicker::new(window, cx));
        let events = cx.subscribe(&picker, |this, _, event, cx| {
            if let PickerEvent::Picked(driver) = event {
                cx.emit(AddDataSourceRequested(*driver));
            }
            this.picker = None;
            cx.notify();
        });
        // The popover has just focused itself.
        picker.focus_handle(cx).focus(window, cx);
        Open {
            picker,
            _events: events,
        }
    }
}
