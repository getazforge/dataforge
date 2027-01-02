//! The form of a foreign key: the table it points at, its columns in pairs with that
//! table's, and what it does when the row it points at goes or gets another key.

use df_core::{
    ColumnId, DraftColumn, DraftPair, Field, Part, ReferentialAction, referential_actions,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::*;

use super::form::Slot;
use super::{Node, TableDesigner};
use crate::form_layout::row;
use crate::icons::icon_button;

/// Where the draft keeps what a foreign key does on one of the two events.
type ActionOf = fn(&mut df_core::DraftForeignKey) -> &mut Option<ReferentialAction>;

impl TableDesigner {
    pub(super) fn write_foreign_key(
        &mut self,
        at: usize,
        slot: Slot,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let named = |column: &&DraftColumn| !value.is_empty() && column.name == value;
        let column = self.draft.columns.iter().find(named).map(|of| of.id);
        let Some(key) = self.draft.foreign_keys.get_mut(at) else {
            return;
        };
        match slot {
            Slot::RefSchema => key.ref_schema = value,
            Slot::RefTable => key.ref_table = value,
            Slot::Column(ix) => {
                if let Some(pair) = key.pairs.get_mut(ix) {
                    pair.column = column;
                }
            }
            Slot::TargetColumn(ix) => {
                if let Some(pair) = key.pairs.get_mut(ix) {
                    pair.target = value;
                }
            }
            _ => key.name = value,
        }
        if matches!(slot, Slot::RefSchema | Slot::RefTable) {
            // The columns picked belong to the table left.
            for (ix, pair) in key.pairs.iter_mut().enumerate() {
                pair.target.clear();
                let input = self.form.input(self.selected, Slot::TargetColumn(ix));
                if let Some(input) = input.map(|input| input.read(cx).input.clone()) {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }
        }
        self.offer(window, cx);
    }

    pub(super) fn foreign_key_rows(&self, at: usize, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(key) = self.draft.foreign_keys.get(at) else {
            return Vec::new();
        };
        let mut rows: Vec<Div> = [Slot::Name, Slot::RefSchema, Slot::RefTable]
            .into_iter()
            .filter_map(|slot| self.text_row(slot, cx))
            .collect();
        let pairs = self.pairs(at, key.pairs.len(), cx);
        rows.push(self.marked("Columns", Some(Field::Columns), pairs, cx));
        // What the server has of a locked one is shown whole.
        if self.locked().is_none() {
            let (on_delete, on_update) = (key.on_delete, key.on_update);
            rows.push(row("On delete").child(self.action_menu(
                "designer-on-delete",
                at,
                on_delete,
                |key| &mut key.on_delete,
                cx,
            )));
            rows.push(row("On update").child(self.action_menu(
                "designer-on-update",
                at,
                on_update,
                |key| &mut key.on_update,
                cx,
            )));
        }
        rows
    }

    /// One line per pair, the table's column and the one it points at.
    fn pairs(&self, at: usize, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let fixed = self.running || self.locked().is_some();
        let muted = cx.theme().muted_foreground;
        let lines: Vec<_> = (0..count)
            .map(|ix| {
                let side = |slot: Slot| {
                    let input = self.input(slot).cloned();
                    self.mark(slot.field(), div().children(input), cx)
                };
                h_flex()
                    .gap_1()
                    .child(side(Slot::Column(ix)))
                    .child(Icon::new(IconName::ArrowRight).small().text_color(muted))
                    .child(side(Slot::TargetColumn(ix)))
                    .child(
                        icon_button(("designer-pair-remove", ix), IconName::Minus, "Remove")
                            .disabled(fixed)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_pair(at, ix, window, cx);
                            })),
                    )
            })
            .collect();
        v_flex()
            .gap_1()
            .items_start()
            .children(lines.into_iter().map(Styled::w_full))
            .child(
                icon_button("designer-pair-add", IconName::Plus, "Add")
                    .disabled(fixed)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.add_pair(at, window, cx)),
                    ),
            )
    }

    fn add_pair(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.draft.foreign_keys.get_mut(at) else {
            return;
        };
        key.pairs.push(DraftPair::default());
        let last = key.pairs.len() - 1;
        self.open_form(window, cx);
        self.focus_slot(Slot::Column(last), window, cx);
        self.changed(cx);
    }

    /// The keyboard goes to the pair that takes its place.
    fn remove_pair(&mut self, at: usize, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.draft.foreign_keys.get_mut(at) else {
            return;
        };
        if ix < key.pairs.len() {
            key.pairs.remove(ix);
        }
        let left = key.pairs.len();
        self.open_form(window, cx);
        match left.checked_sub(1) {
            Some(last) => self.focus_slot(Slot::Column(ix.min(last)), window, cx),
            None => self.focus(window, cx),
        }
        self.changed(cx);
    }

    /// What the engine can do, with what it does by itself first.
    fn action_menu(
        &self,
        id: &'static str,
        at: usize,
        chosen: Option<ReferentialAction>,
        of: ActionOf,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let offered = referential_actions(self.engine);
        let usual = offered.first().copied();
        let options = offered.iter().map(|&action| (action.sql(), Some(action)));
        let set = move |this: &mut Self, action, _: &mut Window, _: &mut Context<Self>| {
            if let Some(key) = this.draft.foreign_keys.get_mut(at) {
                *of(key) = Some(action).filter(|action| *action != usual).flatten();
            }
        };
        self.choice_menu(id, options.collect(), chosen.or(usual), None, set, cx)
    }

    /// The columns that can still be chosen for one side of a pair: those no other pair of
    /// the foreign key has.
    pub(super) fn pair_offers(&self, slot: Slot) -> Vec<SharedString> {
        let Node::Item(Part::ForeignKey, at) = self.selected else {
            return Vec::new();
        };
        let Some(key) = self.draft.foreign_keys.get(at) else {
            return Vec::new();
        };
        let others = |ix: usize| {
            let pairs = key.pairs.iter().enumerate();
            pairs.filter(move |(other, _)| *other != ix)
        };
        let free: Vec<String> = match slot {
            Slot::Column(ix) => {
                let free = |id: ColumnId| others(ix).all(|(_, pair)| pair.column != Some(id));
                let columns = self.own_columns().into_iter();
                columns
                    .filter(|(id, _)| free(*id))
                    .map(|(_, name)| name)
                    .collect()
            }
            Slot::TargetColumn(ix) => {
                let mut columns = self.target_columns(at);
                columns.retain(|name| others(ix).all(|(_, pair)| pair.target != *name));
                columns
            }
            _ => Vec::new(),
        };
        free.into_iter().map(SharedString::from).collect()
    }

    /// The columns a foreign key can point at: the table's own when it points at itself.
    fn target_columns(&self, at: usize) -> Vec<String> {
        let Some(key) = self.draft.foreign_keys.get(at) else {
            return Vec::new();
        };
        if key.ref_schema == self.draft.schema && key.ref_table == self.draft.name {
            let own = self.own_columns().into_iter();
            return own.map(|(_, name)| name).collect();
        }
        let table = (key.ref_schema.clone(), key.ref_table.clone());
        self.catalog
            .columns
            .get(&table)
            .cloned()
            .unwrap_or_default()
    }
}
