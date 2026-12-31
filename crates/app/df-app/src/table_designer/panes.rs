//! What the form of the selected node shows: its inputs, its boxes and the columns it
//! picks, each marked when it keeps the table from being created.

use df_core::{ColumnId, Field, Part};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::form::Slot;
use super::{Node, TableDesigner};
use crate::form_layout::{check_row, row, script_block};

impl TableDesigner {
    /// Whether `field` of the selected node keeps the table from being created.
    fn wrong(&self, field: Field) -> bool {
        let (part, position) = match self.selected {
            Node::Table => (None, 0),
            Node::Item(part, position) => (Some(part), position),
            Node::Folder(_) | Node::Removed(..) => return false,
        };
        self.draft.problems().iter().any(|problem| {
            (problem.part, problem.position, problem.field) == (part, position, field)
        })
    }

    /// A row of the form, its label and control marked when `field` is wrong.
    pub(super) fn marked(
        &self,
        label: &'static str,
        field: Option<Field>,
        control: impl IntoElement,
        cx: &App,
    ) -> Div {
        let wrong = field.is_some_and(|field| self.wrong(field));
        row(label)
            .items_start()
            .when(wrong, |row| row.text_color(cx.theme().danger))
            .child(self.mark(field, control, cx))
    }

    /// A control that takes the width left, with a border when `field` is wrong.
    pub(super) fn mark(&self, field: Option<Field>, control: impl IntoElement, cx: &App) -> Div {
        let wrong = field.is_some_and(|field| self.wrong(field));
        div()
            .flex_1()
            .min_w_0()
            .rounded_md()
            .when(wrong, |control| {
                control.border_1().border_color(cx.theme().danger)
            })
            .text_color(cx.theme().foreground)
            .child(control)
    }

    /// The row of a text of the draft, when the form on screen has it.
    pub(super) fn text_row(&self, slot: Slot, cx: &App) -> Option<Div> {
        let input = self.input(slot)?.clone();
        Some(self.marked(slot.label(), slot.field(), input, cx))
    }

    fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        set: impl Fn(&mut Self, bool) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let checkbox = Checkbox::new(id)
            .label(label)
            .checked(checked)
            .disabled(self.running || self.locked().is_some())
            .on_click(cx.listener(move |this, &checked, _, cx| {
                set(this, checked);
                // A key's name depends on its kind.
                this.lock_inputs(cx);
                this.changed(cx);
            }));
        check_row(checkbox)
    }

    /// One box per column, numbered in the order they are picked in when there are
    /// several.
    fn checklist<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        columns: Vec<(T, String)>,
        picked: &[T],
        pick: impl Fn(&mut Self, T, bool) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let boxes = columns.into_iter().enumerate().map(|(at, (column, name))| {
            let order = picked.iter().position(|of| *of == column);
            let label = match order {
                Some(order) if picked.len() > 1 => format!("{name}  {}", order + 1),
                _ => name,
            };
            let pick = pick.clone();
            Checkbox::new((id, at))
                .label(label)
                .checked(order.is_some())
                .disabled(self.running || self.locked().is_some())
                .on_click(cx.listener(move |this, &checked, _, cx| {
                    pick(this, column.clone(), checked);
                    this.changed(cx);
                }))
        });
        v_flex().id(id).gap_1().children(boxes).into_any_element()
    }

    pub(super) fn own_columns(&self) -> Vec<(ColumnId, String)> {
        let columns = self.draft.columns.iter();
        columns
            .filter(|column| !column.name.is_empty())
            .map(|column| (column.id, column.name.clone()))
            .collect()
    }

    pub(super) fn form(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = |slot: Slot, cx: &mut Context<Self>| self.text_row(slot, cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut push = |row: Option<Div>| rows.extend(row.map(IntoElement::into_any_element));
        match self.selected {
            Node::Table => {
                push(text(Slot::Name, cx));
                push(text(Slot::Comment, cx));
            }
            Node::Item(Part::Column, at) => {
                let Some(column) = self.draft.columns.get(at) else {
                    return v_flex();
                };
                let id = column.id;
                push(text(Slot::Name, cx));
                push(text(Slot::Type, cx));
                push(Some(self.toggle(
                    "designer-not-null",
                    "Not null",
                    column.not_null,
                    move |this, checked| {
                        if let Some(column) = this.draft.columns.get_mut(at) {
                            column.not_null = checked;
                        }
                    },
                    cx,
                )));
                push(Some(self.toggle(
                    "designer-primary-key",
                    "Primary key",
                    self.draft.in_primary_key(id),
                    move |this, checked| this.draft.set_in_primary_key(id, checked),
                    cx,
                )));
                push(text(Slot::Default, cx));
                push(text(Slot::Comment, cx));
            }
            Node::Item(Part::Key, at) => {
                let Some(key) = self.draft.keys.get(at) else {
                    return v_flex();
                };
                push(text(Slot::Name, cx));
                push(Some(self.toggle(
                    "designer-primary-key",
                    "Primary key",
                    key.primary,
                    move |this, checked| this.draft.set_primary_key(at, checked),
                    cx,
                )));
                let columns = self.checklist(
                    "designer-columns",
                    self.own_columns(),
                    &key.columns,
                    move |this, column, checked| {
                        if let Some(key) = this.draft.keys.get_mut(at) {
                            set_member(&mut key.columns, column, checked);
                        }
                    },
                    cx,
                );
                push(Some(self.marked(
                    "Columns",
                    Some(Field::Columns),
                    columns,
                    cx,
                )));
            }
            Node::Item(Part::ForeignKey, at) => {
                self.foreign_key_rows(at, cx)
                    .into_iter()
                    .for_each(|row| push(Some(row)));
            }
            Node::Item(Part::Index, at) => {
                let Some(index) = self.draft.indexes.get(at) else {
                    return v_flex();
                };
                push(text(Slot::Name, cx));
                let columns = self.checklist(
                    "designer-columns",
                    self.own_columns(),
                    &index.columns,
                    move |this, column, checked| {
                        if let Some(index) = this.draft.indexes.get_mut(at) {
                            set_member(&mut index.columns, column, checked);
                        }
                    },
                    cx,
                );
                push(Some(self.marked(
                    "Columns",
                    Some(Field::Columns),
                    columns,
                    cx,
                )));
                push(Some(self.toggle(
                    "designer-unique",
                    "Unique",
                    index.unique,
                    move |this, checked| {
                        if let Some(index) = this.draft.indexes.get_mut(at) {
                            index.unique = checked;
                        }
                    },
                    cx,
                )));
            }
            Node::Item(Part::Check, _) => push(text(Slot::Expression, cx)),
            Node::Folder(_) | Node::Removed(..) => {}
        }
        let locked = self.locked().map(|definition| {
            script_block("designer-definition", definition.to_owned(), cx).into_any_element()
        });
        v_flex().gap_2().children(rows).children(locked)
    }
}

/// Puts `item` last in the list, or takes it out.
fn set_member<T: PartialEq>(list: &mut Vec<T>, item: T, member: bool) {
    list.retain(|of| *of != item);
    if member {
        list.push(item);
    }
}
