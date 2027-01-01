//! The content of the "Restore" dialog: the tool and its options, the dump, the database it
//! goes into, and the command line they make. It runs nothing.

use std::path::{Path, PathBuf};

use df_core::dump::{DumpFormat, RestoreOptions, find_tool, restore_tools};
use df_driver_api::Engine;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

use crate::backend::{Backend, ToolJob};
use crate::data_transfer::{cancel_button, discard_buttons};
use crate::dialog::{DialogBody, message};
use crate::form_layout::{check_row, row, script_block};
use crate::transfer::{self, PathChanged, PathField, PathFor, Transfer};

/// What is done with the options chosen and their command line.
pub type Run = Box<dyn Fn(RestoreOptions, String, &mut Window, &mut App)>;

pub(super) struct RestoreView {
    source: Backend,
    program: Entity<PathField>,
    /// The program last proposed, which another format replaces unless it was changed.
    proposed: PathBuf,
    file: Entity<PathField>,
    file_input: Entity<InputState>,
    database: Entity<InputState>,
    format: DumpFormat,
    drop_first: bool,
    single_transaction: bool,
    /// What it is going to run, or why it cannot.
    command: Option<Result<String, String>>,
    /// The database the dialog opened with.
    first_database: String,
    /// Asking whether to lose what was changed.
    discarding: bool,
    /// The one this is in, closed once there is something to ask.
    pub dialog: Option<DialogId>,
    /// Reading the script, to ask with the databases it goes to.
    reading: Option<Task<()>>,
    /// Why the script is not restored.
    refused: Option<SharedString>,
    run: Run,
    asking: Task<()>,
    finding: Task<()>,
    guessing: Task<()>,
    _changed: [Subscription; 5],
}

impl RestoreView {
    pub fn new(
        source: Backend,
        database: String,
        run: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |id, label, path_for| {
            cx.new(|cx| PathField::new(id, label, path_for, Path::new(""), window, cx))
        };
        let program = PathFor::Program(Transfer::Restore);
        let program = field("restore-program", "Program", program);
        let dump = PathFor::ExistingFile(Transfer::Restore);
        let file = field("restore-path", "File", dump);
        let first_database = database.clone();
        let database = cx.new(|cx| InputState::new(window, cx).default_value(database));
        let changed = [
            cx.observe(&program, |_, _, cx| cx.notify()),
            cx.observe(&file, |_, _, cx| cx.notify()),
            cx.subscribe(&program, |this, _, _: &PathChanged, cx| this.changed(cx)),
            cx.subscribe_in(&file, window, |this, _, _: &PathChanged, window, cx| {
                this.guess_format(window, cx);
                this.changed(cx);
            }),
            cx.subscribe(&database, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.changed(cx);
                }
            }),
        ];
        let mut view = Self {
            source,
            program,
            proposed: PathBuf::new(),
            file_input: file.read(cx).input().clone(),
            file,
            database,
            format: DumpFormat::Plain,
            drop_first: false,
            single_transaction: false,
            command: None,
            first_database,
            discarding: false,
            dialog: None,
            reading: None,
            refused: None,
            run,
            asking: Task::ready(()),
            finding: Task::ready(()),
            guessing: Task::ready(()),
            _changed: changed,
        };
        view.propose_program(window, cx);
        view
    }

    /// Proposes the format's tool by its name, then by where it is.
    fn propose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tools = restore_tools(self.source.engine(), self.format);
        self.propose(tools.first().copied().unwrap_or_default(), window, cx);
        let found = cx.background_spawn(async move {
            let mut tools = tools.iter();
            tools.find_map(|tool| find_tool(Path::new(tool)))
        });
        self.finding = cx.spawn_in(window, async move |this, cx| {
            if let Some(found) = found.await {
                // The view goes with its dialog.
                let _ = this.update_in(cx, |this, window, cx| this.propose(found, window, cx));
            }
        });
    }

    /// Takes `program`, unless another than the last proposed was typed.
    fn propose(
        &mut self,
        program: impl Into<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.program.read(cx).path(cx) != self.proposed {
            return;
        }
        self.proposed = program.into();
        self.program.update(cx, |field, cx| {
            field.set_path(&self.proposed, window, cx);
        });
    }

    fn is_postgres(&self) -> bool {
        self.source.engine() == Engine::Postgres
    }

    /// Takes the format the file has, if it is one that can be read.
    fn guess_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_postgres() {
            return;
        }
        let path = self.file.read(cx).path(cx);
        let format = cx.background_spawn(async move {
            // Opening a pipe would wait for who writes to it.
            path.is_file().then(|| DumpFormat::of_file(&path).ok())?
        });
        self.guessing = cx.spawn_in(window, async move |this, cx| {
            if let Some(format) = format.await {
                // The view goes with its dialog.
                let _ = this.update_in(cx, |this, window, cx| {
                    this.choose_format(format, window, cx);
                });
            }
        });
    }

    fn choose_format(&mut self, format: DumpFormat, window: &mut Window, cx: &mut Context<Self>) {
        if self.format != format {
            self.format = format;
            self.propose_program(window, cx);
            self.changed(cx);
        }
    }

    fn drop_first(&self) -> bool {
        self.drop_first && self.format == DumpFormat::Custom
    }

    fn options(&self, cx: &App) -> RestoreOptions {
        RestoreOptions {
            tool: self.program.read(cx).path(cx),
            format: self.format,
            database: self.database.read(cx).value().to_string(),
            file: self.file.read(cx).path(cx),
            drop_first: self.drop_first(),
            single_transaction: self.single_transaction,
            script: None,
        }
    }

    /// Reads the script, then closes the dialog and hands on what was chosen.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(command)) = self.command.clone() else {
            return;
        };
        let mut options = self.options(cx);
        let script = self.source.read_script(options.clone());
        self.refused = None;
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let script = script.await;
            // The view goes with its dialog.
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = None;
                cx.notify();
                match script {
                    Ok(script) => {
                        options.script = script;
                        if let Some(dialog) = this.dialog {
                            window.close_dialog_by_id(dialog, cx);
                        }
                        (this.run)(options, command, window, cx);
                    }
                    Err(why) => this.refused = Some(why.into()),
                }
            });
        }));
        cx.notify();
    }

    /// Asks for the command line of what is chosen now.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let job = ToolJob::Restore(self.options(cx));
        let command = self.source.tool_command(job);
        // The one shown is no longer what would run.
        self.command = None;
        self.reading = None;
        self.refused = None;
        self.asking = cx.spawn(async move |this, cx| {
            let command = command.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| {
                this.command = Some(command);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// What only the PostgreSQL tools take.
    fn postgres_rows(&self, cx: &mut Context<Self>) -> [Div; 3] {
        let view = cx.entity();
        let format =
            transfer::dump_format_menu("restore-format", self.format, move |format, window, cx| {
                view.update(cx, |view, cx| view.choose_format(format, window, cx));
            });
        [
            row("Format").child(format),
            check_row(
                Checkbox::new("restore-drop-first")
                    .label("Drop first, if exists")
                    .checked(self.drop_first())
                    .disabled(self.format == DumpFormat::Plain)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.drop_first = on;
                        this.changed(cx);
                    })),
            ),
            check_row(
                Checkbox::new("restore-single-transaction")
                    .label("In one transaction")
                    .checked(self.single_transaction)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.single_transaction = on;
                        this.changed(cx);
                    })),
            ),
        ]
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let ready = self.file.read(cx).is_usable()
            && self.program.read(cx).is_usable()
            && !self.database.read(cx).value().is_empty()
            && matches!(self.command, Some(Ok(_)));
        let action = Button::new("restore-run")
            .label("Restore…")
            .primary()
            .loading(self.reading.is_some())
            .disabled(!ready || self.reading.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.read(window, cx)));
        h_flex()
            .justify_end()
            .gap_2()
            .child(cancel_button(cx))
            .child(action)
    }
}

impl DialogBody for RestoreView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        Some(&self.file_input)
    }

    /// With something changed the first Escape asks, and another goes back to it.
    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        let options = self.options(cx);
        let unchanged = options.file.as_os_str().is_empty()
            && options.tool == self.proposed
            && options.database == self.first_database
            && !options.drop_first
            && !options.single_transaction;
        if unchanged {
            return true;
        }
        self.reading = None;
        self.discarding = !self.discarding;
        cx.notify();
        false
    }

    fn width() -> Option<Pixels> {
        Some(px(720.))
    }
}

impl Render for RestoreView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let options = self.is_postgres().then(|| self.postgres_rows(cx));
        let command = self.command.clone().map(|command| match command {
            Ok(command) => script_block("restore-command", command, cx).into_any_element(),
            Err(why) => message("restore-refusal", why.into(), danger).into_any_element(),
        });
        let refused = self.refused.clone();
        let refused = refused.map(|why| message("restore-refused", why, danger));
        let database = Input::new(&self.database).small().aria_label("Database");
        let database = div().id("restore-database").test_support().child(database);
        v_flex()
            .gap_2()
            .child(row("Program").child(self.program.clone()))
            .child(row("File").child(self.file.clone()))
            .child(row("Database").child(database.flex_1()))
            .children(options.into_iter().flatten())
            .children(command)
            .children(refused)
            .child(match self.discarding {
                true => discard_buttons(|this: &mut Self| this.discarding = false, cx),
                false => self.buttons(cx),
            })
    }
}
