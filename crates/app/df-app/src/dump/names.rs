//! A field that chooses several names of a list, in a popover.

use std::collections::BTreeSet;

use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Escape, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::*;

use crate::check_list::check_list;

/// Names written out on the button; more are counted.
const NAMED: usize = 3;
const LABEL_WIDTH: Pixels = px(420.);

/// Other names are chosen.
pub struct NamesChanged;

pub struct NamesField {
    /// Names the field for tests.
    id: &'static str,
    offered: Vec<String>,
    chosen: BTreeSet<String>,
    /// What choosing none stands for, and whether that can be chosen.
    none: (&'static str, bool),
    pub disabled: bool,
    open: bool,
    search: Entity<InputState>,
    _typed: Subscription,
}

impl EventEmitter<NamesChanged> for NamesField {}

impl NamesField {
    pub fn new(
        id: &'static str,
        none: (&'static str, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let typed = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            id,
            offered: Vec::new(),
            chosen: BTreeSet::new(),
            none,
            disabled: false,
            open: false,
            search,
            _typed: typed,
        }
    }

    /// Replaces the names, keeping chosen those that are still there.
    pub fn offer(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        self.chosen.retain(|name| names.contains(name));
        self.offered = names;
        cx.notify();
    }

    /// In the order they are offered.
    pub fn chosen(&self) -> impl Iterator<Item = &String> {
        let offered = self.offered.iter();
        offered.filter(|name| self.chosen.contains(*name))
    }

    pub fn choose(&mut self, name: String, on: bool, cx: &mut Context<Self>) {
        if on {
            self.chosen.insert(name);
        } else {
            self.chosen.remove(&name);
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(NamesChanged);
        cx.notify();
    }

    fn label(&self) -> String {
        let count = self.chosen.len();
        match count {
            0 => self.none.0.to_owned(),
            1..=NAMED => self.chosen().cloned().collect::<Vec<_>>().join(", "),
            _ => format!("{count} of {}", self.offered.len()),
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> Div {
        let (none, can_be_none) = self.none;
        let all = can_be_none.then(|| {
            Checkbox::new("names-all")
                .label(none)
                .checked(self.chosen.is_empty())
                .on_change(cx.listener(|this, _, _, cx| {
                    this.chosen.clear();
                    this.changed(cx);
                }))
        });
        let boxes: Vec<(String, Checkbox)> = self
            .offered
            .iter()
            .map(|name| {
                let checkbox = Checkbox::new(SharedString::from(format!("name-{name}")))
                    .label(name.clone())
                    .checked(self.chosen.contains(name));
                let chosen = name.clone();
                let checkbox = checkbox.on_change(cx.listener(move |this, on: &bool, _, cx| {
                    this.choose(chosen.clone(), *on, cx);
                }));
                (name.clone(), checkbox)
            })
            .collect();
        check_list(&self.search, None, all, boxes, cx)
            // Escape closes the list and not the dialog under it.
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                cx.stop_propagation();
                this.open = false;
                cx.notify();
            }))
    }
}

impl Render for NamesField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let trigger = Button::new(self.id)
            .small()
            .max_w(LABEL_WIDTH)
            .label(self.label())
            .dropdown_caret(true);
        if self.disabled {
            return trigger.disabled(true).into_any_element();
        }
        let search = self.search.clone();
        let popover = Popover::new((self.id, 0_usize))
            .p_2()
            .trigger(trigger)
            .open(self.open)
            .on_open_change(move |open, window, cx| {
                let open = *open;
                this.update(cx, |this, cx| {
                    this.open = open;
                    cx.notify();
                });
                if open {
                    search.focus_handle(cx).focus(window, cx);
                }
            });
        if !self.open {
            return popover.into_any_element();
        }
        let list = cx.entity();
        popover
            .track_focus(&self.search.focus_handle(cx))
            .content(move |_, _, cx| list.update(cx, |this, cx| this.list(cx)))
            .into_any_element()
    }
}
