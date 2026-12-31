//! The content of the "Dump" dialog: the tool and its options, the file, and the command
//! line they make. It runs nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use df_core::dump::{DumpFormat, DumpOptions, dump_tools, find_tool};
use df_core::transfer::TableId;
use df_driver_api::Engine;
use df_sql::quote;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, Disableable, v_flex};
use gpui_kit::*;

use super::DumpOf;
use super::names::{NamesChanged, NamesField};
use crate::backend::Backend;
use crate::data_transfer::{dialog_buttons, discard_buttons};
use crate::dialog::{DialogBody, message};
use crate::explorer::relations;
use crate::form_layout::{check_row, row, script_block};
use crate::transfer::{self, PathChanged, PathField, PathFor, Place, Transfer};

type Run = Box<dyn Fn(&Backend, DumpOptions, String, &mut App)>;

/// The boxes, as they were ticked.
#[derive(Clone, Copy, Default)]
struct Ticked {
    drop_first: bool,
    create_database: bool,
    data_only: bool,
}

pub(super) struct DumpView {
    source: Backend,
    pub(super) program: Entity<PathField>,
    pub(super) file: Entity<PathField>,
    file_input: Entity<InputState>,
    pub(super) schemas: Entity<NamesField>,
    pub(super) tables: Entity<NamesField>,
    /// What each schema holds, once it has answered.
    listed: BTreeMap<String, Vec<String>>,
    format: DumpFormat,
    ticked: Ticked,
    /// What it is going to run, or why it cannot.
    command: Option<Result<String, String>>,
    listing_error: Option<SharedString>,
    /// What the dialog opened with.
    first: DumpOptions,
    /// Asking whether to lose what was changed.
    discarding: bool,
    run: Run,
    asking: Task<()>,
    listing: Task<()>,
    _finding: Task<()>,
    _changed: [Subscription; 6],
}

impl DumpView {
    pub fn new(of: DumpOf, run: Run, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let DumpOf {
            source,
            schemas: offered,
            schema,
        } = of;
        let engine = source.engine();
        let database = source.source().map(|source| source.database);
        let name = schema.clone().or(database.ok()).unwrap_or_default();
        let format = DumpFormat::Plain;
        let path = transfer::proposed_file(&name, extension(format));
        let tools = dump_tools(engine);
        // Until it is known where it is.
        let tool = PathBuf::from(tools.first().copied().unwrap_or_default());

        let mut field = |id, label, path_for, path: &Path, window: &mut Window| {
            cx.new(|cx| PathField::new(id, label, path_for, path, window, cx))
        };
        let program = PathFor::Program(Transfer::Dump);
        let program = field("dump-program", "Program", program, &tool, window);
        let new_file = PathFor::NewFile(Transfer::Dump);
        let file = field("dump-path", "File", new_file, &path, window);
        let none = match engine {
            Engine::Postgres => ("All schemas", true),
            _ => ("Choose", false),
        };
        let schemas = cx.new(|cx| {
            let mut field = NamesField::new("dump-schemas", none, window, cx);
            field.offer(offered, cx);
            if let Some(schema) = schema {
                field.choose(schema, true, cx);
            }
            field
        });
        let all = ("All tables", true);
        let tables = cx.new(|cx| NamesField::new("dump-tables", all, window, cx));
        let changed = [
            cx.observe(&program, |_, _, cx| cx.notify()),
            cx.observe(&file, |_, _, cx| cx.notify()),
            cx.subscribe(&program, |this, _, _: &PathChanged, cx| this.changed(cx)),
            cx.subscribe(&file, |this, _, _: &PathChanged, cx| this.changed(cx)),
            cx.subscribe(&schemas, |this, _, _: &NamesChanged, cx| {
                this.list_tables(cx);
                this.changed(cx);
            }),
            cx.subscribe(&tables, |this, _, _: &NamesChanged, cx| this.changed(cx)),
        ];
        let found = cx.background_spawn(async move {
            let mut tools = tools.iter();
            tools.find_map(|tool| find_tool(Path::new(tool)))
        });
        let finding = cx.spawn_in(window, async move |this, cx| {
            if let Some(found) = found.await {
                // The view goes with its dialog.
                let _ =
                    this.update_in(cx, |this, window, cx| this.found(&tool, &found, window, cx));
            }
        });
        let mut view = Self {
            source,
            program,
            file_input: file.read(cx).input().clone(),
            file,
            schemas,
            tables,
            listed: BTreeMap::new(),
            format,
            ticked: Ticked::default(),
            command: None,
            listing_error: None,
            first: DumpOptions::new(format, "", ""),
            discarding: false,
            run,
            asking: Task::ready(()),
            listing: Task::ready(()),
            _finding: finding,
            _changed: changed,
        };
        view.first = view.options(cx);
        view.list_tables(cx);
        view.changed(cx);
        view
    }

    /// Takes the tool found, unless another was typed meanwhile.
    fn found(&mut self, looked: &Path, found: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.program.read(cx).path(cx) == looked {
            self.first.tool = found.to_owned();
            self.program
                .update(cx, |program, cx| program.set_path(found, window, cx));
        }
    }

    fn is_postgres(&self) -> bool {
        self.source.engine() == Engine::Postgres
    }

    fn options(&self, cx: &App) -> DumpOptions {
        let ticked = self.ticked();
        let chosen: Vec<&String> = self.tables.read(cx).chosen().collect();
        let tables = self.table_ids(cx).into_iter();
        DumpOptions {
            tool: self.program.read(cx).path(cx),
            format: self.format,
            schemas: self.schemas.read(cx).chosen().cloned().collect(),
            tables: tables
                .filter(|(name, _)| chosen.contains(&name))
                .map(|(_, table)| table)
                .collect(),
            file: self.file.read(cx).path(cx),
            drop_first: ticked.drop_first,
            create_database: ticked.create_database,
            data_only: ticked.data_only,
        }
    }

    /// The boxes that count: an archive is told the first two when it is restored, and
    /// there is nothing to drop in one with only data.
    fn ticked(&self) -> Ticked {
        let plain = self.format == DumpFormat::Plain;
        let Ticked {
            drop_first,
            create_database,
            data_only,
        } = self.ticked;
        Ticked {
            drop_first: drop_first && plain && !data_only,
            create_database: create_database && plain,
            data_only,
        }
    }

    /// The tables of the schemas chosen, by the names they are offered under.
    fn table_ids(&self, cx: &App) -> Vec<(String, TableId)> {
        let schemas = self.schemas.read(cx).chosen();
        let listed = schemas.filter_map(|schema| Some((schema, self.listed.get(schema)?)));
        listed
            .flat_map(|(schema, tables)| {
                tables.iter().map(|table| {
                    let id = TableId {
                        schema: schema.clone(),
                        table: table.clone(),
                    };
                    (quote::qualified(schema, table), id)
                })
            })
            .collect()
    }

    /// Offers the tables of the schemas chosen, reading those of a new one.
    fn list_tables(&mut self, cx: &mut Context<Self>) {
        let chosen: Vec<String> = self.schemas.read(cx).chosen().cloned().collect();
        // Tables of several MySQL databases do not fit in one dump.
        let has_tables = match self.is_postgres() {
            true => !chosen.is_empty(),
            false => chosen.len() == 1,
        };
        let offered = match has_tables {
            true => self
                .table_ids(cx)
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
            false => Vec::new(),
        };
        self.tables.update(cx, |tables, cx| {
            tables.disabled = !has_tables;
            tables.offer(offered, cx);
        });
        let unlisted = chosen
            .into_iter()
            .find(|schema| has_tables && !self.listed.contains_key(schema));
        let Some(schema) = unlisted else {
            self.listing = Task::ready(());
            return;
        };
        self.listing_error = None;
        let objects = self.source.schema(&schema);
        self.listing = cx.spawn(async move |this, cx| {
            let objects = objects.await;
            // The view goes with its dialog.
            let _ = this.update(cx, |this, cx| match objects {
                Ok(objects) => {
                    this.listed
                        .insert(schema, relations(&objects).cloned().collect());
                    this.list_tables(cx);
                }
                Err(error) => {
                    this.listing_error = Some(error.into());
                    cx.notify();
                }
            });
        });
    }

    /// Asks for the command line of what is chosen now.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let command = self.source.dump_command(self.options(cx));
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

    pub(super) fn choose_format(
        &mut self,
        format: DumpFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (from, to) = (extension(self.format), extension(format));
        self.format = format;
        self.file.update(cx, |file, cx| {
            file.change_extension(from, to, window, cx);
        });
        self.changed(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Ticked)) {
        change(&mut self.ticked);
        self.changed(cx);
    }

    /// What only `pg_dump` takes.
    fn postgres_rows(&self, cx: &mut Context<Self>) -> [Div; 4] {
        let view = cx.entity();
        let format = transfer::format_menu(
            "dump-format",
            vec![
                ("Plain SQL".into(), DumpFormat::Plain),
                ("Custom".into(), DumpFormat::Custom),
            ],
            &self.format,
            move |format, window, cx| {
                view.update(cx, |view, cx| view.choose_format(format, window, cx));
            },
        );
        let plain = self.format == DumpFormat::Plain;
        let ticked = self.ticked();
        [
            row("Format").child(format),
            check_row(
                Checkbox::new("dump-drop-first")
                    .label("Drop first, if exists")
                    .checked(ticked.drop_first)
                    .disabled(!plain || ticked.data_only)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.tick(cx, |ticked| ticked.drop_first = on);
                    })),
            ),
            check_row(
                Checkbox::new("dump-create-database")
                    .label("Create database")
                    .checked(ticked.create_database)
                    .disabled(!plain)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.tick(cx, |ticked| ticked.create_database = on);
                    })),
            ),
            check_row(
                Checkbox::new("dump-data-only")
                    .label("Data only")
                    .checked(ticked.data_only)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.tick(cx, |ticked| ticked.data_only = on);
                    })),
            ),
        ]
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let file = self.file.read(cx);
        let ready = file.is_usable()
            && self.program.read(cx).is_usable()
            && matches!(self.command, Some(Ok(_)));
        let action = Button::new("dump-run");
        let action = match file.place() {
            Place::Taken => action.label("Replace file").danger(),
            _ => action.label("Dump").primary(),
        };
        let run = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(Ok(command)) = &this.command {
                (this.run)(&this.source, this.options(cx), command.clone(), cx);
            }
        };
        dialog_buttons(action, ready, run, cx)
    }
}

fn extension(format: DumpFormat) -> &'static str {
    match format {
        DumpFormat::Plain => "sql",
        DumpFormat::Custom => "dump",
    }
}

impl DialogBody for DumpView {
    fn first_input(&self) -> Option<&Entity<InputState>> {
        Some(&self.file_input)
    }

    /// With something changed the first Escape asks, and another goes back to it.
    fn allows_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.options(cx) == self.first {
            return true;
        }
        self.discarding = !self.discarding;
        cx.notify();
        false
    }

    fn width() -> Option<Pixels> {
        Some(px(720.))
    }
}

impl Render for DumpView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let schemas = match self.is_postgres() {
            true => "Schemas",
            false => "Databases",
        };
        let listing_error = self.listing_error.clone();
        let options = self.is_postgres().then(|| self.postgres_rows(cx));
        let command = self.command.clone().map(|command| match command {
            Ok(command) => script_block("dump-command", command, cx).into_any_element(),
            Err(why) => message("dump-refusal", why.into(), danger).into_any_element(),
        });
        v_flex()
            .gap_2()
            .child(row("Program").child(self.program.clone()))
            .child(row("File").child(self.file.clone()))
            .child(row(schemas).child(self.schemas.clone()))
            .child(
                row("Tables")
                    .child(self.tables.clone())
                    .children(listing_error.map(|why| message("dump-tables-error", why, danger))),
            )
            .children(options.into_iter().flatten())
            .children(command)
            .child(match self.discarding {
                true => discard_buttons(|this: &mut Self| this.discarding = false, cx),
                false => self.buttons(cx),
            })
    }
}
