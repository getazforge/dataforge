//! "New column…" of a table's card: a dialog with the column's name and type and the script
//! that adds it. Nothing is sent until that script is confirmed.

use std::rc::Rc;

use df_core::{TableChange, TableEdit, column_types};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use super::DiagramPanel;
use crate::backend::Backend;
use crate::dialog::{DialogBody, message, open_dialog};
use crate::editor_area::ask_about_pending;
use crate::form_layout::{row, script_block};
use crate::notifications::{Level, Notice, notify};
use crate::production;
use crate::suggest::{SuggestEvent, SuggestInput};
use crate::table_designer::TableApplied;

enum ColumnEvent {
    /// The table has the column.
    Added,
    /// The user wants out, and has not been asked about the column yet.
    Cancelled,
}

struct NewColumnView {
    backend: Backend,
    edit: TableEdit,
    name: Entity<InputState>,
    data_type: Entity<SuggestInput>,
    running: bool,
    /// Why the server refused the script.
    error: Option<SharedString>,
    _typed: [Subscription; 2],
}

impl EventEmitter<ColumnEvent> for NewColumnView {}

impl NewColumnView {
    fn new(backend: Backend, edit: TableEdit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (name, data_type) = match edit.changes() {
            [TableChange::AddColumn(column)] => (column.name.clone(), column.data_type.clone()),
            _ => Default::default(),
        };
        let name = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(name);
            // Typing replaces the name it starts with.
            input.select_all(window, cx);
            input
        });
        let data_type = cx.new(|cx| {
            let mut input = SuggestInput::new("column-type", "Type", data_type, window, cx);
            let types = column_types(backend.engine()).into_iter();
            input.set_offers(types.map(SharedString::from).collect(), cx);
            input
        });
        let typed = [
            cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typed(cx);
                }
            }),
            cx.subscribe(&data_type, |this, _, event: &SuggestEvent, cx| {
                if matches!(event, SuggestEvent::Changed(_)) {
                    this.typed(cx);
                }
            }),
        ];
        Self {
            backend,
            edit,
            name,
            data_type,
            running: false,
            error: None,
            _typed: typed,
        }
    }

    /// The name and the type, without the spaces around them.
    fn column(&self, cx: &App) -> [String; 2] {
        let data_type = &self.data_type.read(cx).input;
        [&self.name, data_type].map(|input| input.read(cx).value().trim().to_owned())
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let [name, data_type] = self.column(cx);
        self.edit.set_column(name, data_type);
        self.error = None;
        cx.notify();
    }

    /// Runs the script shown, asking first where a console would.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (source, engine) = (self.backend.source_name(), self.backend.engine());
        let Ok(confirmation) = self.edit.confirmation(engine) else {
            return;
        };
        let question = production::question(&source, engine, confirmation.script(), cx);
        let Some(question) = question else {
            return self.send(cx);
        };
        let view = cx.entity();
        let run = move |_: &mut Window, cx: &mut App| view.update(cx, |view, cx| view.send(cx));
        production::ask(question, run, window, cx);
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Ok(confirmation) = self.edit.confirmation(self.backend.engine()) else {
            return;
        };
        let answer = self.backend.run_script(confirmation);
        self.set_running(true, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.set_running(false, cx);
                match answer {
                    Ok(()) => cx.emit(ColumnEvent::Added),
                    Err(error) => this.failed(error, cx),
                }
            });
        })
        .detach();
    }

    /// The column cannot be edited while its script runs.
    fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        self.running = running;
        self.error = None;
        self.data_type.update(cx, |input, cx| {
            input.disabled = running;
            cx.notify();
        });
        cx.notify();
    }
}

impl DialogBody for NewColumnView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        Some(&self.name)
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    /// Stops a running script; otherwise the column is asked about, and only that answer
    /// closes the dialog.
    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.running {
            self.backend.stop_action();
        } else {
            cx.emit(ColumnEvent::Cancelled);
        }
        false
    }
}

impl Render for NewColumnView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (script, refused) = match self.edit.confirmation(self.backend.engine()) {
            Ok(confirmation) => (confirmation.script().to_owned(), false),
            Err(refusal) => (refusal.to_string(), true),
        };
        let unfinished = self.column(cx).iter().any(String::is_empty);
        let danger = cx.theme().danger;
        let error = self.error.clone();
        let name = Input::new(&self.name)
            .small()
            .aria_label("Name")
            .disabled(self.running);
        v_flex()
            .gap_3()
            .child(row("Name").child(div().flex_1().child(name)))
            .child(row("Type").child(div().flex_1().child(self.data_type.clone())))
            .child(script_block("column-script", script, cx))
            .children(error.map(|error| message("column-error", error, danger)))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("column-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.allows_close(cx);
                            })),
                    )
                    .child(
                        Button::new("column-apply")
                            .primary()
                            .label("Apply")
                            .loading(self.running)
                            .disabled(self.running || refused || unfinished)
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    ),
            )
    }
}

impl DiagramPanel {
    pub(super) fn new_column(&mut self, table: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.diagram().and_then(|diagram| diagram.new_column(table)) else {
            return;
        };
        let backend = self.backend.clone();
        let view = cx.new(|cx| NewColumnView::new(backend, edit, window, cx));
        let title = format!("New column in {table}");
        let dialog = open_dialog(title.into(), &view, window, cx);
        let table = table.to_owned();
        let answered = move |this: &mut Self,
                             view: &Entity<NewColumnView>,
                             event: &ColumnEvent,
                             window: &mut Window,
                             cx: &mut Context<Self>| match event {
            ColumnEvent::Added => {
                window.close_dialog_by_id(dialog, cx);
                this.reload(&table, cx);
                cx.emit(TableApplied(this.schema.clone()));
            }
            ColumnEvent::Cancelled => {
                let question = view.read(cx).edit.cancel().question;
                let discard = move |window: &mut Window, cx: &mut App| {
                    window.close_dialog_by_id(dialog, cx);
                };
                ask_about_pending(question, Rc::new(discard), window, cx);
            }
        };
        self.dialog = Some(cx.subscribe_in(&view, window, answered));
    }

    /// Reads the card of a table again.
    fn reload(&mut self, table: &str, cx: &mut Context<Self>) {
        let described = self.backend.diagram_table(&self.schema, table);
        let title = format!("{table} could not be read again");
        cx.spawn(async move |this, cx| {
            let described = described.await;
            // The tab may have been closed.
            let _ = this.update(cx, |this, cx| match described {
                Ok(described) => this.change(|diagram| diagram.update(described), cx),
                Err(error) => notify(Notice::new(Level::Error, title).detail(error), cx),
            });
        })
        .detach();
    }
}
