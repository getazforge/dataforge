//! What the form of the selected node shows: its inputs, its boxes and the columns it
//! picks, each marked when it keeps the table from being created.

use df_core::{ColumnId, DraftColumn, Field, Part};
use df_driver_api::Engine;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, v_flex};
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
        outlined(field.is_some_and(|field| self.wrong(field)), control, cx)
    }

    /// The row of a text of the draft, when the form on screen has it.
    pub(super) fn text_row(&self, slot: Slot, cx: &App) -> Option<Div> {
        let input = self.input(slot)?.clone();
        Some(self.marked(slot.label(), slot.field(), input, cx))
    }

    /// A box for something that is or is not; `fixed` when it cannot be changed.
    pub(super) fn checkbox(
        &self,
        id: impl Into<ElementId>,
        checked: bool,
        fixed: bool,
        set: impl Fn(&mut Self, bool) + 'static,
        cx: &mut Context<Self>,
    ) -> Checkbox {
        Checkbox::new(id)
            .checked(checked)
            .disabled(self.running || fixed || self.locked().is_some())
            .on_click(cx.listener(move |this, &checked, _, cx| {
                set(this, checked);
                // A key's name depends on its kind.
                this.lock_inputs(cx);
                this.changed(cx);
            }))
    }

    fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        set: impl Fn(&mut Self, bool) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        check_row(self.checkbox(id, checked, false, set, cx).label(label))
    }

    /// Whether the column at `at` takes nulls.
    pub(super) fn not_null_box(
        &self,
        id: impl Into<ElementId>,
        at: usize,
        column: &DraftColumn,
        cx: &mut Context<Self>,
    ) -> Checkbox {
        // An identity is never null, but for SQLite's.
        let fixed = self.engine != Engine::Sqlite && self.draft.has_identity(self.engine, column);
        let set = move |this: &mut Self, checked| {
            if let Some(column) = this.draft.columns.get_mut(at) {
                column.not_null = checked;
            }
        };
        self.checkbox(id, column.not_null, fixed, set, cx)
    }

    /// A button with the one chosen of `options`, which lists them. `refusal` is why none
    /// other can be.
    pub(super) fn choice_menu<T, F>(
        &self,
        id: &'static str,
        options: Vec<(&'static str, T)>,
        chosen: T,
        refusal: Option<&'static str>,
        set: F,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<T, F>
    where
        T: Copy + PartialEq + 'static,
        F: Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Clone + 'static,
    {
        let label = options.iter().find(|(_, option)| *option == chosen);
        let designer = cx.entity();
        Button::new(id)
            .small()
            .label(label.map_or("", |(label, _)| label))
            .dropdown_caret(true)
            .disabled(self.running || refusal.is_some())
            .when_some(refusal, |button, why| button.tooltip(why))
            .dropdown_menu(move |menu, _, _| {
                options.iter().fold(menu, |menu, &(label, option)| {
                    let (designer, set) = (designer.clone(), set.clone());
                    let item = PopupMenuItem::new(label).checked(option == chosen);
                    menu.item(item.on_click(move |_, window, cx| {
                        designer.update(cx, |this, cx| {
                            set(this, option, window, cx);
                            this.changed(cx);
                        });
                    }))
                })
            })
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
                let not_null = self.not_null_box("designer-not-null", at, column, cx);
                push(Some(check_row(not_null.label("Not null"))));
                push(Some(self.toggle(
                    "designer-primary-key",
                    "Primary key",
                    self.draft.in_primary_key(id),
                    move |this, checked| this.draft.set_in_primary_key(id, checked),
                    cx,
                )));
                push(text(Slot::Default, cx));
                self.identity_rows(at, cx)
                    .into_iter()
                    .for_each(|row| push(Some(row)));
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
            Node::Folder(Part::Column) => return v_flex().size_full().child(self.columns_grid(cx)),
            Node::Folder(_) | Node::Removed(..) => {}
        }
        let locked = self.locked().map(|definition| {
            script_block("designer-definition", definition.to_owned(), cx).into_any_element()
        });
        v_flex().gap_2().children(rows).children(locked)
    }
}

/// A control that takes the width left, with a border when it is `wrong`.
pub(super) fn outlined(wrong: bool, control: impl IntoElement, cx: &App) -> Div {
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

/// Puts `item` last in the list, or takes it out.
fn set_member<T: PartialEq>(list: &mut Vec<T>, item: T, member: bool) {
    list.retain(|of| *of != item);
    if member {
        list.push(item);
    }
}
