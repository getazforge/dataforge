//! The content of the "New index" dialog: the index's name, its columns in the order they
//! are ticked, the statement they make and the server's answer when it fails. It runs
//! nothing.

use df_core::{CoreError, Index, ScriptConfirmation};
use df_driver_api::{Engine, TableDetails};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::super::column_form::script_block;
use super::super::confirm::ConfirmEvent;
use crate::dialog::{DialogBody, message};

pub(super) struct NewIndexView {
    schema: String,
    table: String,
    engine: Engine,
    name: Entity<InputState>,
    /// The table's, once read.
    columns: Option<Vec<String>>,
    /// The ones to index, by position in `columns`.
    picked: Vec<usize>,
    unique: bool,
    running: bool,
    error: Option<SharedString>,
    _name_events: Subscription,
}

impl NewIndexView {
    pub fn new(
        schema: String,
        table: String,
        engine: Engine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let name_events = cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.changed(cx);
            }
        });
        Self {
            schema,
            table,
            engine,
            name,
            columns: None,
            picked: Vec::new(),
            unique: false,
            running: false,
            error: None,
            _name_events: name_events,
        }
    }

    pub fn loaded(&mut self, details: Result<TableDetails, String>, cx: &mut Context<Self>) {
        match details {
            Ok(details) => {
                let columns = details.columns.into_iter();
                self.columns = Some(columns.map(|column| column.name).collect());
            }
            Err(why) => self.error = Some(why.into()),
        }
        cx.notify();
    }

    /// The last failure is of another statement.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    fn pick(&mut self, column: usize, picked: bool, cx: &mut Context<Self>) {
        self.picked.retain(|&other| other != column);
        if picked {
            self.picked.push(column);
        }
        self.changed(cx);
    }

    /// The script to run, or why the engine takes none; `None` until the index has a name
    /// and a column.
    pub fn script(&self, cx: &App) -> Option<Result<ScriptConfirmation, CoreError>> {
        let name = self.name.read(cx).value();
        let columns = self.columns.as_ref()?;
        if name.trim().is_empty() || self.picked.is_empty() {
            return None;
        }
        let index = Index {
            name: name.to_string(),
            columns: self.picked.iter().map(|&ix| columns[ix].clone()).collect(),
            unique: self.unique,
        };
        let script =
            ScriptConfirmation::create_index(self.engine, &self.schema, &self.table, &index);
        Some(script)
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.error = None;
        cx.emit(ConfirmEvent::Run);
        cx.notify();
    }

    fn column_boxes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let columns = self.columns.iter().flatten().enumerate();
        let boxes = columns.map(|(ix, column)| {
            Checkbox::new(("index-column", ix))
                .label(column.clone())
                .checked(self.picked.contains(&ix))
                .disabled(self.running)
                .on_click(cx.listener(move |this, &picked, _, cx| this.pick(ix, picked, cx)))
        });
        v_flex()
            .id("index-columns")
            .max_h(px(240.))
            .overflow_y_scroll()
            .gap_2()
            .children(boxes)
    }

    fn buttons(&self, runnable: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let cancel = Button::new("new-index-cancel")
            .label("Cancel")
            .on_click(cx.listener(|this, _, window, cx| {
                // While the script runs, the dialog stays for its answer.
                if this.running {
                    cx.emit(ConfirmEvent::Stop);
                } else {
                    window.close_dialog(cx);
                }
            }));
        let create = Button::new("new-index-create")
            .primary()
            .label("Create")
            .loading(self.running)
            .disabled(!runnable)
            .on_click(cx.listener(|this, _, _, cx| this.create(cx)));
        h_flex().justify_end().gap_2().child(cancel).child(create)
    }
}

impl DialogBody for NewIndexView {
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
}

impl EventEmitter<ConfirmEvent> for NewIndexView {}

impl Render for NewIndexView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (script, refusal) = match self.script(cx) {
            Some(Ok(confirmation)) => (Some(confirmation.script().to_owned()), None),
            Some(Err(refusal)) => (None, Some(SharedString::from(refusal.to_string()))),
            None => (None, None),
        };
        let runnable = script.is_some() && !self.running;
        let danger = cx.theme().danger;
        let error = refusal.or_else(|| self.error.clone());
        let name = div()
            .id("index-name")
            .test_support()
            .child(Input::new(&self.name).disabled(self.running));
        let unique = Checkbox::new("index-unique")
            .label("Unique")
            .checked(self.unique)
            .disabled(self.running)
            .on_click(cx.listener(|this, &unique, _, cx| {
                this.unique = unique;
                this.changed(cx);
            }));
        v_flex()
            .gap_3()
            .child(v_flex().gap_1().child("Name").child(name))
            .child(
                v_flex()
                    .gap_1()
                    .child("Columns")
                    .child(self.column_boxes(cx)),
            )
            .child(unique)
            .children(script.map(|script| script_block("new-index-script", script, cx)))
            .children(error.map(|error| message("new-index-error", error, danger)))
            .child(self.buttons(runnable, cx))
    }
}
