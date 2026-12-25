//! The content of the "New table" dialog: the table's name, its columns, the script
//! they make and the server's answer when it fails. It runs nothing.

use df_core::{Column, CoreError, ScriptConfirmation, TableDesign};
use df_driver_api::Engine;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::super::actions::DialogBody;
use super::super::confirm::{ConfirmEvent, message};

/// The widths of the two column headings and of the inputs under them.
const NAME_WIDTH: Pixels = px(180.);
const TYPE_WIDTH: Pixels = px(200.);

pub(super) struct NewTableView {
    schema: String,
    engine: Engine,
    name: Entity<InputState>,
    columns: Vec<ColumnRow>,
    /// Of the column list, so that an added row is in view.
    scroll: ScrollHandle,
    /// Tells a row apart from the others after one is removed.
    next_row: usize,
    running: bool,
    error: Option<SharedString>,
    _name_events: Subscription,
}

struct ColumnRow {
    id: usize,
    name: Entity<InputState>,
    data_type: Entity<InputState>,
    not_null: bool,
    primary_key: bool,
    _events: [Subscription; 2],
}

impl NewTableView {
    /// Starts with one empty column.
    pub fn new(
        schema: String,
        engine: Engine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let name_events = Self::follow(&name, cx);
        let mut view = Self {
            schema,
            engine,
            name,
            columns: Vec::new(),
            scroll: ScrollHandle::new(),
            next_row: 0,
            running: false,
            error: None,
            _name_events: name_events,
        };
        view.add_column(window, cx);
        view
    }

    /// Typing changes the script, so the last failure no longer applies.
    fn follow(input: &Entity<InputState>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.changed(cx);
            }
        })
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    fn add_column(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx));
        let data_type = cx.new(|cx| InputState::new(window, cx));
        let events = [Self::follow(&name, cx), Self::follow(&data_type, cx)];
        self.columns.push(ColumnRow {
            id: self.next_row,
            name,
            data_type,
            not_null: false,
            primary_key: false,
            _events: events,
        });
        self.next_row += 1;
        self.scroll.scroll_to_bottom();
        self.changed(cx);
    }

    /// `None` until the table and every column are named and typed.
    fn design(&self, cx: &App) -> Option<TableDesign> {
        let text = |input: &Entity<InputState>| {
            let value = input.read(cx).value();
            (!value.trim().is_empty()).then(|| value.to_string())
        };
        let mut design = TableDesign {
            schema: self.schema.clone(),
            table: text(&self.name)?,
            ..TableDesign::default()
        };
        for row in &self.columns {
            let name = text(&row.name)?;
            if row.primary_key {
                design.primary_key.push(name.clone());
            }
            design.columns.push(Column {
                name,
                data_type: text(&row.data_type)?,
                not_null: row.not_null,
            });
        }
        (!design.columns.is_empty()).then_some(design)
    }

    /// The script to run, or why the engine takes none; `None` while the design is
    /// incomplete.
    pub fn script(&self, cx: &App) -> Option<Result<ScriptConfirmation, CoreError>> {
        let design = self.design(cx)?;
        Some(ScriptConfirmation::create_table(self.engine, &design))
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.error = None;
        cx.emit(ConfirmEvent::Run);
        cx.notify();
    }

    /// The box of one of a column's two flags.
    fn flag(
        &self,
        id: (&'static str, usize),
        label: &'static str,
        checked: bool,
        set: fn(&mut ColumnRow, bool),
        cx: &mut Context<Self>,
    ) -> Checkbox {
        let row_id = id.1;
        Checkbox::new(id)
            .label(label)
            .checked(checked)
            .disabled(self.running)
            .on_click(cx.listener(move |this, &checked, _, cx| {
                if let Some(row) = this.columns.iter_mut().find(|row| row.id == row_id) {
                    set(row, checked);
                    this.changed(cx);
                }
            }))
    }

    fn row(&self, row: &ColumnRow, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = row.id;
        let input = |key: &'static str, label: &'static str, state, width| {
            div()
                .id((key, id))
                .test_support()
                .w(width)
                .child(Input::new(state).aria_label(label).disabled(self.running))
        };
        h_flex()
            .gap_2()
            .child(input("column-name", "Column name", &row.name, NAME_WIDTH))
            .child(input("column-type", "Type", &row.data_type, TYPE_WIDTH))
            .child(self.flag(
                ("not-null", id),
                "Not null",
                row.not_null,
                |row, checked| row.not_null = checked,
                cx,
            ))
            .child(self.flag(
                ("primary-key", id),
                "Primary key",
                row.primary_key,
                |row, checked| row.primary_key = checked,
                cx,
            ))
            .child(
                Button::new(("remove-column", id))
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip("Remove column")
                    .disabled(self.running)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.columns.retain(|row| row.id != id);
                        this.changed(cx);
                    })),
            )
    }

    fn buttons(&self, runnable: bool, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("new-table-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| {
                        // While the script runs, the dialog stays for its answer.
                        if this.running {
                            cx.emit(ConfirmEvent::Stop);
                        } else {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .child(
                Button::new("new-table-create")
                    .primary()
                    .label("Create")
                    .loading(self.running)
                    .disabled(!runnable)
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            )
    }
}

impl DialogBody for NewTableView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        Some(&self.name)
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.running = false;
        self.error = Some(error.into());
        cx.notify();
    }

    fn width() -> Option<Pixels> {
        Some(px(680.))
    }
}

impl EventEmitter<ConfirmEvent> for NewTableView {}

impl Render for NewTableView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (script, refusal) = match self.script(cx) {
            Some(Ok(confirmation)) => (Some(confirmation.script().to_owned()), None),
            Some(Err(refusal)) => (None, Some(SharedString::from(refusal.to_string()))),
            None => (None, None),
        };
        let runnable = script.is_some() && !self.running;
        let rows: Vec<_> = self.columns.iter().map(|row| self.row(row, cx)).collect();
        let theme = cx.theme();
        let (muted, danger) = (theme.muted, theme.danger);
        let mono = theme.mono_font_family.clone();
        let script = script.map(|script| {
            div()
                .id("new-table-script")
                .test_support()
                .role(Role::Label)
                .aria_label(script.clone())
                .max_h(px(200.))
                .overflow_y_scroll()
                .p_2()
                .rounded_md()
                .bg(muted)
                .font_family(mono)
                .child(script)
        });
        v_flex()
            .gap_3()
            .child(
                v_flex().gap_1().child("Table name").child(
                    div()
                        .id("table-name")
                        .test_support()
                        .child(Input::new(&self.name).disabled(self.running)),
                ),
            )
            .child(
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
                            .id("new-table-columns")
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .gap_2()
                            .children(rows),
                    ),
            )
            .child(
                h_flex().child(
                    Button::new("add-column")
                        .small()
                        .icon(IconName::Plus)
                        .label("Add column")
                        .disabled(self.running)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_column(window, cx);
                            if let Some(row) = this.columns.last() {
                                row.name.focus_handle(cx).focus(window, cx);
                            }
                        })),
                ),
            )
            .children(script)
            .children(refusal.map(|refusal| message("new-table-refusal", refusal, danger)))
            .children(
                self.error
                    .clone()
                    .map(|error| message("new-table-error", error, danger)),
            )
            .child(self.buttons(runnable, cx))
    }
}
