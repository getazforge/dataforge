//! The content of the "Edit table" dialog: the columns, the script of what was changed
//! and the server's answer when it fails. It runs nothing.

use df_core::{CoreError, ScriptConfirmation};
use df_driver_api::{Engine, TableDefinition};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::super::column_form::{ColumnInputs, add_column_button, column_list};
use super::super::confirm::ConfirmEvent;
use super::draft::Draft;
use crate::dialog::{DialogBody, message};
use crate::form_layout::script_block;

enum Columns {
    Loading,
    /// Why the server's definition could not be read.
    Unread(SharedString),
    /// The definition as read, which a script may repeat parts of.
    Read(Box<TableDefinition>, Draft, Vec<ColumnRow>),
}

struct ColumnRow {
    inputs: ColumnInputs,
    /// Set on a column that is not on the server yet: what its box shows.
    added: Option<bool>,
    _events: [Subscription; 2],
}

pub(super) struct EditTableView {
    schema: String,
    table: String,
    engine: Engine,
    columns: Columns,
    /// Of the column list, so that an added row is in view.
    scroll: ScrollHandle,
    next_row: usize,
    running: bool,
    /// Set while the user is asked whether to lose the changes.
    discarding: bool,
    error: Option<SharedString>,
}

impl EditTableView {
    pub fn new(schema: String, table: String, engine: Engine) -> Self {
        Self {
            schema,
            table,
            engine,
            columns: Columns::Loading,
            scroll: ScrollHandle::new(),
            next_row: 0,
            running: false,
            discarding: false,
            error: None,
        }
    }

    pub fn loaded(
        &mut self,
        definition: Result<TableDefinition, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.columns = match definition {
            Ok(definition) => {
                let columns: Vec<_> = definition
                    .columns
                    .iter()
                    .map(|column| (column.name.clone(), column.type_name.clone()))
                    .collect();
                let rows = columns
                    .iter()
                    .enumerate()
                    .map(|(id, (name, data_type))| {
                        Self::row_of(id, name, data_type, None, window, cx)
                    })
                    .collect();
                self.next_row = columns.len();
                Columns::Read(Box::new(definition), Draft::new(columns), rows)
            }
            Err(why) => Columns::Unread(why.into()),
        };
        cx.notify();
    }

    fn row_of(
        id: usize,
        name: &str,
        data_type: &str,
        added: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ColumnRow {
        let inputs = ColumnInputs::new(id, name, data_type, window, cx);
        let events = [
            Self::follow(&inputs.name, id, Draft::set_name, cx),
            Self::follow(&inputs.data_type, id, Draft::set_type, cx),
        ];
        ColumnRow {
            inputs,
            added,
            _events: events,
        }
    }

    fn follow(
        input: &Entity<InputState>,
        id: usize,
        set: fn(&mut Draft, usize, &str),
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value();
                this.edit(cx, |draft, _| set(draft, id, &value));
            }
        })
    }

    /// Changes the draft; the last failure and question no longer apply.
    fn edit(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Draft, &mut Vec<ColumnRow>),
    ) {
        if let Columns::Read(_, draft, rows) = &mut self.columns {
            change(draft, rows);
            self.error = None;
            self.discarding = false;
            cx.notify();
        }
    }

    fn add_column(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_row;
        let row = Self::row_of(id, "", "", Some(false), window, cx);
        row.inputs.name.focus_handle(cx).focus(window, cx);
        self.next_row += 1;
        self.scroll.scroll_to_bottom();
        self.edit(cx, |draft, rows| {
            draft.add(id);
            rows.push(row);
        });
    }

    /// The script to run, or why the engine takes none; `None` while there is no change
    /// or one is incomplete.
    pub fn script(&self) -> Option<Result<ScriptConfirmation, CoreError>> {
        let Columns::Read(definition, draft, _) = &self.columns else {
            return None;
        };
        let changes = draft.changes().filter(|changes| !changes.is_empty())?;
        Some(ScriptConfirmation::modify_table_with(
            self.engine,
            definition,
            &self.schema,
            &self.table,
            &changes,
        ))
    }

    fn is_pending(&self) -> bool {
        matches!(&self.columns, Columns::Read(_, draft, _) if draft.is_pending())
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.discarding = false;
        self.error = None;
        cx.emit(ConfirmEvent::Run);
        cx.notify();
    }

    /// What Cancel and Escape do: stop the run, or ask before losing changes.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running {
            cx.emit(ConfirmEvent::Stop);
        } else if self.allows_close(cx) {
            window.close_dialog(cx);
        }
    }

    fn row(&self, row: &ColumnRow, draft: &Draft, cx: &mut Context<Self>) -> Div {
        let id = row.inputs.id;
        let dropped = draft.is_dropped(id);
        let controls = row.inputs.row(self.running || dropped);
        let button = |key: &'static str| {
            Button::new((key, id))
                .ghost()
                .small()
                .disabled(self.running)
        };
        match row.added {
            Some(not_null) => controls
                .child(
                    Checkbox::new(("not-null", id))
                        .label("Not null")
                        .checked(not_null)
                        .disabled(self.running)
                        .on_click(cx.listener(move |this, &checked, _, cx| {
                            this.edit(cx, |draft, rows| {
                                draft.set_not_null(id, checked);
                                if let Some(row) = rows.iter_mut().find(|row| row.inputs.id == id) {
                                    row.added = Some(checked);
                                }
                            });
                        })),
                )
                .child(
                    button("remove-column")
                        .icon(IconName::Close)
                        .tooltip("Remove column")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit(cx, |draft, rows| {
                                draft.remove(id);
                                rows.retain(|row| row.inputs.id != id);
                            });
                        })),
                ),
            None if dropped => controls.child(button("restore-column").label("Undo").on_click(
                cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |draft, _| draft.restore(id));
                }),
            )),
            None => controls.child(
                button("drop-column")
                    .icon(IconName::Delete)
                    .tooltip("Drop column")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(cx, |draft, _| draft.drop_column(id));
                    })),
            ),
        }
    }

    fn buttons(&self, runnable: bool, cx: &mut Context<Self>) -> Div {
        let row = h_flex().justify_end().items_center().gap_2();
        if self.discarding {
            return row
                .child(div().flex_1().child("Discard changes?"))
                .child(
                    Button::new("edit-table-keep")
                        .label("Keep editing")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.discarding = false;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("edit-table-discard")
                        .danger()
                        .label("Discard")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                );
        }
        let row = row.child(
            Button::new("edit-table-cancel")
                .label("Cancel")
                .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
        );
        if !matches!(self.columns, Columns::Read(..)) {
            return row;
        }
        row.child(
            Button::new("edit-table-apply")
                .primary()
                .label("Apply")
                .loading(self.running)
                .disabled(!runnable)
                .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
        )
    }
}

impl DialogBody for EditTableView {
    /// The columns are not there yet when the dialog opens.
    fn first_input(&self) -> Option<&Entity<InputState>> {
        None
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.running = false;
        self.error = Some(error.into());
        cx.notify();
    }

    /// With changes pending the first Escape asks, and another goes back to them.
    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.running {
            return false;
        }
        if !self.is_pending() {
            return true;
        }
        self.discarding = !self.discarding;
        cx.notify();
        false
    }

    fn width() -> Option<Pixels> {
        Some(px(560.))
    }
}

impl EventEmitter<ConfirmEvent> for EditTableView {}

impl Render for EditTableView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (script, refusal) = match self.script() {
            Some(Ok(confirmation)) => (Some(confirmation.script().to_owned()), None),
            Some(Err(refusal)) => (None, Some(SharedString::from(refusal.to_string()))),
            None => (None, None),
        };
        let runnable = script.is_some() && !self.running;
        let danger = cx.theme().danger;
        let body =
            match &self.columns {
                Columns::Loading => v_flex().child("Loading…"),
                Columns::Unread(why) => {
                    v_flex().child(message("edit-table-unread", why.clone(), danger))
                }
                Columns::Read(_, draft, rows) => {
                    let rows: Vec<_> = rows.iter().map(|row| self.row(row, draft, cx)).collect();
                    v_flex()
                        .gap_3()
                        .child(column_list("edit-table-columns", &self.scroll, rows))
                        .child(h_flex().child(add_column_button(self.running).on_click(
                            cx.listener(|this, _, window, cx| this.add_column(window, cx)),
                        )))
                }
            };
        v_flex()
            .gap_3()
            .child(body)
            .children(script.map(|script| script_block("edit-table-script", script, cx)))
            .children(refusal.map(|refusal| message("edit-table-refusal", refusal, danger)))
            .children(
                self.error
                    .clone()
                    .map(|error| message("edit-table-error", error, danger)),
            )
            .child(self.buttons(runnable, cx))
    }
}
