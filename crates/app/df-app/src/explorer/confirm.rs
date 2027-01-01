//! The content of the dialog that confirms a destructive command or a restore: its options,
//! the statement or command line it will run, and the server's answer when it fails. It runs
//! nothing.

use df_core::{Confirmation, DbObject, ObjectAction};
use df_driver_api::Engine;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::dialog::message;
use crate::production::TypedName;

pub enum ConfirmEvent {
    /// Run what the dialog shows.
    Run,
    /// Cancel the running statement.
    Stop,
}

/// What the dialog shows for an action beyond its statement, which depends on the engine.
struct EngineFit {
    /// Whether the user chooses the drop's or the truncate's option.
    offers_option: bool,
    warning: Option<&'static str>,
}

/// Fits the dialog to `engine`. An option it does not offer is set to the one value
/// the engine takes.
fn fit(engine: Engine, action: &mut ObjectAction) -> EngineFit {
    let mut fit = EngineFit {
        offers_option: !matches!(action, ObjectAction::Rename { .. }),
        warning: None,
    };
    if !engine.speaks_mysql() && engine != Engine::SqlServer {
        return fit;
    }
    match action {
        ObjectAction::Drop {
            object, cascade, ..
        } => {
            *cascade = false;
            fit.offers_option = false;
            // Unlike a PostgreSQL schema, a database that is not empty drops too.
            // SQL Server refuses to drop a schema that still has objects.
            if engine.speaks_mysql() && matches!(object, DbObject::Schema { .. }) {
                fit.warning = Some("Drops all its tables, views and data.");
            }
        }
        // `truncate` always restarts `auto_increment` and reseeds `identity`.
        ObjectAction::Truncate {
            restart_identity, ..
        } => {
            *restart_identity = true;
            fit.offers_option = false;
        }
        ObjectAction::Rename { .. } => {}
    }
    fit
}

/// Whether the action drops a table or a schema, or empties a table.
fn loses_whole(action: &ObjectAction) -> bool {
    match action {
        ObjectAction::Drop { object, .. } => {
            matches!(object, DbObject::Table { .. } | DbObject::Schema { .. })
        }
        ObjectAction::Truncate { .. } => true,
        ObjectAction::Rename { .. } => false,
    }
}

/// What is confirmed.
enum Asked {
    Action {
        action: ObjectAction,
        engine: Engine,
        fit: EngineFit,
    },
    /// Its command line.
    Restore(String),
}

pub struct ConfirmView {
    asked: Asked,
    /// Only for a rename.
    name: Option<Entity<InputState>>,
    /// Asked for before production loses a table or a schema, or is restored into.
    typed_name: Option<TypedName>,
    running: bool,
    error: Option<SharedString>,
    _name_events: Option<Subscription>,
}

impl ConfirmView {
    /// For a rename, `current_name` is what the name field starts with; for a loss on a
    /// `production` source, what has to be typed.
    pub fn new(
        mut action: ObjectAction,
        current_name: &str,
        engine: Engine,
        production: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = matches!(action, ObjectAction::Rename { .. }).then(|| {
            let current_name = current_name.to_owned();
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).default_value(current_name);
                // Typing replaces the old name.
                input.select_all(window, cx);
                input
            })
        });
        let name_events = name.as_ref().map(|input| {
            cx.subscribe(input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let typed = input.read(cx).value().to_string();
                    if let Asked::Action { action, .. } = &mut this.asked
                        && let ObjectAction::Rename { new_name, .. } = action
                    {
                        *new_name = typed;
                        this.error = None;
                        cx.notify();
                    }
                }
            })
        });
        let typed_name = (production && loses_whole(&action))
            .then(|| TypedName::new(current_name.to_owned().into(), window, cx));
        let fit = fit(engine, &mut action);
        Self {
            asked: Asked::Action {
                action,
                engine,
                fit,
            },
            name,
            typed_name,
            running: false,
            error: None,
            _name_events: name_events,
        }
    }

    /// For a restore that ends in `database`, whose name has to be typed on a `production`
    /// source.
    pub fn restore(
        command_line: String,
        database: String,
        production: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            asked: Asked::Restore(command_line),
            name: None,
            typed_name: production.then(|| TypedName::new(database.into(), window, cx)),
            running: false,
            error: None,
            _name_events: None,
        }
    }

    pub fn first_input(&self) -> Option<&Entity<InputState>> {
        let typed = self.typed_name.as_ref().map(TypedName::input);
        self.name.as_ref().or(typed)
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.running = false;
        self.error = Some(error.into());
        cx.notify();
    }

    /// The action and its statement, if it has one to run.
    pub fn confirmed(&self) -> Option<(&ObjectAction, Confirmation)> {
        let Asked::Action { action, engine, .. } = &self.asked else {
            return None;
        };
        Some((action, action.preview(*engine).ok()?))
    }

    /// What to confirm, or why there is nothing to run.
    fn statement(&self) -> Result<String, String> {
        match &self.asked {
            Asked::Action { action, engine, .. } => match action.preview(*engine) {
                Ok(confirmation) => Ok(confirmation.statement().to_owned()),
                Err(refusal) => Err(refusal.to_string()),
            },
            Asked::Restore(command_line) => Ok(command_line.clone()),
        }
    }

    fn can_run(&self, cx: &App) -> bool {
        let unnamed = matches!(
            &self.asked,
            Asked::Action { action: ObjectAction::Rename { new_name, .. }, .. }
                if new_name.is_empty()
        );
        let typed = self
            .typed_name
            .as_ref()
            .is_none_or(|name| name.is_typed(cx));
        !self.running && !unnamed && typed
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.error = None;
        cx.emit(ConfirmEvent::Run);
        cx.notify();
    }

    /// The box of the drop's or the truncate's option, where the engine offers it.
    fn option(&self, cx: &mut Context<Self>) -> Option<Checkbox> {
        let Asked::Action { action, fit, .. } = &self.asked else {
            return None;
        };
        if !fit.offers_option {
            return None;
        }
        let (id, label, checked) = match *action {
            ObjectAction::Drop { cascade, .. } => ("cascade", "Cascade", cascade),
            ObjectAction::Truncate {
                restart_identity, ..
            } => ("restart-identity", "Restart identity", restart_identity),
            ObjectAction::Rename { .. } => return None,
        };
        let checkbox = Checkbox::new(id)
            .label(label)
            .checked(checked)
            .disabled(self.running)
            .on_click(cx.listener(|this, &checked, _, cx| {
                if let Asked::Action { action, .. } = &mut this.asked {
                    match action {
                        ObjectAction::Drop { cascade, .. } => *cascade = checked,
                        ObjectAction::Truncate {
                            restart_identity, ..
                        } => *restart_identity = checked,
                        ObjectAction::Rename { .. } => {}
                    }
                }
                this.error = None;
                cx.notify();
            }));
        Some(checkbox)
    }

    fn buttons(&self, runnable: bool, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("confirm-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| {
                        // While the statement runs, the dialog stays for its answer.
                        if this.running {
                            cx.emit(ConfirmEvent::Stop);
                        } else {
                            window.close_dialog(cx);
                        }
                    })),
            )
            .child(
                Button::new("confirm-run")
                    .danger()
                    .label("Run")
                    .loading(self.running)
                    .disabled(!runnable)
                    .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
            )
    }
}

impl EventEmitter<ConfirmEvent> for ConfirmView {}

impl Render for ConfirmView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let statement = self.statement();
        let runnable = statement.is_ok() && self.can_run(cx);
        let (statement, refusal) = match statement {
            Ok(statement) => (Some(statement), None),
            Err(refusal) => (None, Some(SharedString::from(refusal))),
        };
        let warning = match &self.asked {
            Asked::Action { fit, .. } => fit.warning,
            Asked::Restore(_) => None,
        };
        let theme = cx.theme();
        let (muted, danger) = (theme.muted, theme.danger);
        let mono = theme.mono_font_family.clone();
        let statement = statement.map(|statement| {
            div()
                .id("confirm-statement")
                .test_support()
                .role(Role::Label)
                .aria_label(statement.clone())
                .p_2()
                .rounded_md()
                .bg(muted)
                .font_family(mono)
                .child(statement)
        });
        let message = |id: &'static str, text: SharedString| message(id, text, danger);
        v_flex()
            .gap_3()
            .children(self.name.as_ref().map(Input::new))
            .children(self.option(cx))
            .children(statement)
            .children(warning.map(|warning| message("confirm-warning", warning.into())))
            .children(self.typed_name.as_ref().map(TypedName::render))
            .children(refusal.map(|refusal| message("confirm-refusal", refusal)))
            .children(
                self.error
                    .clone()
                    .map(|error| message("confirm-error", error)),
            )
            .child(self.buttons(runnable, cx))
    }
}
