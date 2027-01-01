//! The part of a column's form that says whether the server numbers its rows, in the way
//! each engine has for it.

use df_core::{Identity, Part};
use df_driver_api::Engine;
use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::form::Slot;
use super::{Node, TableDesigner};
use crate::form_layout::{check_row, row};

/// The two identities of PostgreSQL.
pub(super) const ALWAYS: &str = "generated always";
pub(super) const BY_DEFAULT: &str = "by default";

/// Where an identity keeps the number that `slot` edits.
pub(super) fn number_of(slot: Slot) -> Option<fn(&mut Identity) -> &mut String> {
    match slot {
        Slot::Start | Slot::Seed => Some(|identity| &mut identity.start),
        Slot::Step => Some(|identity| &mut identity.step),
        Slot::Minimum => Some(|identity| &mut identity.minimum),
        Slot::Maximum => Some(|identity| &mut identity.maximum),
        _ => None,
    }
}

impl TableDesigner {
    /// The numbers the engine takes for the identity of the column at `at`, if it has one.
    pub(super) fn identity_slots(&self, at: usize) -> &'static [Slot] {
        let column = self.draft.columns.get(at);
        if column.is_none_or(|column| column.identity.is_none()) {
            return &[];
        }
        match self.engine {
            Engine::Postgres => &[Slot::Start, Slot::Step, Slot::Minimum, Slot::Maximum],
            Engine::SqlServer => &[Slot::Seed, Slot::Step],
            _ => &[],
        }
    }

    pub(super) fn identity_number(&self, node: Node, slot: Slot) -> Option<String> {
        let of = number_of(slot)?;
        let Node::Item(Part::Column, at) = node else {
            return None;
        };
        let mut identity = self.draft.columns.get(at)?.identity.clone()?;
        Some(std::mem::take(of(&mut identity)))
    }

    /// What the engine calls it.
    pub(super) fn identity_label(&self) -> &'static str {
        match self.engine {
            Engine::Postgres | Engine::SqlServer => "Identity",
            Engine::Sqlite => "Autoincrement",
            _ => "Auto increment",
        }
    }

    pub(super) fn identity_rows(&self, at: usize, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(column) = self.draft.columns.get(at) else {
            return Vec::new();
        };
        let refusal = self.draft.identity_refusal(self.engine, column);
        let chosen = self.draft.has_identity(self.engine, column);
        let choice = match self.engine {
            Engine::Postgres => {
                let options = vec![
                    ("none", None),
                    (ALWAYS, Some(true)),
                    (BY_DEFAULT, Some(false)),
                ];
                let chosen = column.identity.as_ref().map(|identity| identity.always);
                let set = move |this: &mut Self,
                                always: Option<bool>,
                                window: &mut Window,
                                cx: &mut Context<Self>| {
                    this.choose_identity(at, always, window, cx);
                };
                let id = "designer-identity";
                row(self.identity_label())
                    .child(self.choice_menu(id, options, chosen, refusal, set, cx))
            }
            _ => {
                let checkbox = Checkbox::new("designer-identity")
                    .label(self.identity_label())
                    .checked(chosen)
                    .disabled(self.running || refusal.is_some())
                    .when_some(refusal, |checkbox, why| checkbox.tooltip(why))
                    .on_click(cx.listener(move |this, &checked: &bool, window, cx| {
                        this.choose_identity(at, checked.then_some(false), window, cx);
                        this.changed(cx);
                    }));
                check_row(checkbox)
            }
        };
        let numbers = self.identity_slots(at).iter();
        std::iter::once(choice)
            .chain(numbers.filter_map(|&slot| self.text_row(slot, cx)))
            .collect()
    }

    /// Makes the column an identity one, `always` or not, with the numbers it has or had on
    /// the server.
    fn choose_identity(
        &mut self,
        at: usize,
        always: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(column) = self.draft.columns.get(at) else {
            return;
        };
        let before = || self.draft.original()?.column(column.id)?.identity.clone();
        let numbers = column.identity.clone().or_else(before);
        let identity = always.map(|always| Identity {
            always,
            ..numbers.unwrap_or_default()
        });
        self.draft.set_identity(self.engine, at, identity);
        // The form has other fields.
        self.open_form(window, cx);
    }
}
