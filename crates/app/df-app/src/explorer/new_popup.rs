//! The "+" above the tree: what can be created, to search and choose from. A table and
//! its parts are designed in a tab; the rest starts from a script in a new console.

use df_core::commands::commands;
use df_core::{NewObject, ObjectKind, Part};
use df_driver_api::Engine;
use gpui_kit::assets::IconName;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::Escape;
use gpui_kit::component::popover::Popover;
use gpui_kit::*;

use super::model::Node;
use super::{
    AddDataSourceRequested, DdlAnswered, ExplorerPanel, NewQueryFileRequested, NewQueryRequested,
};
use crate::data_sources::{EnginePicker, PICKER_WIDTH, PickerEvent};
use crate::icons::action_button;
use crate::palette::restart_highlight;
use crate::popup;
use crate::project_store;

const WIDTH: Pixels = px(260.);
const LIST_HEIGHT: Pixels = px(480.);

/// What is open under the "+", and what to do with its choice.
pub(super) struct Open {
    content: Content,
    _events: Subscription,
}

enum Content {
    Kinds(Entity<NewPopup>),
    Engines(Entity<EnginePicker>),
}

impl Content {
    fn view(&self) -> (AnyView, Pixels) {
        match self {
            Self::Kinds(popup) => (popup.clone().into(), WIDTH),
            Self::Engines(picker) => (picker.clone().into(), PICKER_WIDTH),
        }
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Kinds(popup) => popup.focus_handle(cx),
            Self::Engines(picker) => picker.focus_handle(cx),
        }
    }
}

impl ExplorerPanel {
    /// Whether there is a "+", which the engine tiles take the place of.
    pub fn offers_new(&self, cx: &App) -> bool {
        !self.sources.read(cx).nothing_saved()
    }

    pub(super) fn new_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let popover = Popover::new("explorer-new")
            .p_0()
            .trigger(action_button(
                "explorer-add",
                IconName::Plus,
                "New",
                df_core::keymap::Action::New,
                cx,
            ))
            .open(self.popup.is_some())
            .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                if *open {
                    this.open_new(window, cx);
                    // The popover has just focused itself.
                    this.focus_popup(window, cx);
                } else {
                    this.close_popup(cx);
                }
            }));
        match &self.popup {
            Some(open) => {
                let (view, width) = open.content.view();
                popover
                    .track_focus(&open.content.focus_handle(cx))
                    .content(move |_, _, _| div().w(width).child(view.clone()))
            }
            None => popover,
        }
    }

    /// Opens what the "+" does.
    pub fn open_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.offers_new(cx) || self.popup.is_some() {
            return;
        }
        let on_table = self.target_table(cx).is_some();
        let engine = self.current_root(cx).map(|root| root.backend.engine());
        let entries = entries(engine, on_table, project_store::is_open(cx));
        let popup = cx.new(|cx| NewPopup::new(entries, window, cx));
        let events = cx.subscribe_in(&popup, window, |this, _, event, window, cx| {
            this.close_popup(cx);
            if let NewEvent::Picked(entry) = event {
                this.create(*entry, window, cx);
            }
        });
        self.open_popup(Content::Kinds(popup), events, cx);
    }

    fn open_engines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.new(|cx| EnginePicker::new(window, cx));
        let events = cx.subscribe(&picker, |this, _, event, cx| {
            this.close_popup(cx);
            if let PickerEvent::Picked(driver) = event {
                cx.emit(AddDataSourceRequested(*driver));
            }
        });
        self.open_popup(Content::Engines(picker), events, cx);
        // The popover moves the focus when it opens, not for its next content.
        self.focus_popup(window, cx);
    }

    fn focus_popup(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.popup {
            open.content.focus_handle(cx).focus(window, cx);
        }
    }

    fn open_popup(&mut self, content: Content, events: Subscription, cx: &mut Context<Self>) {
        self.popup = Some(Open {
            content,
            _events: events,
        });
        cx.notify();
    }

    fn close_popup(&mut self, cx: &mut Context<Self>) {
        self.popup = None;
        cx.notify();
    }

    fn create(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry {
            Entry::Console => cx.emit(NewQueryRequested(self.current(cx))),
            Entry::File => cx.emit(NewQueryFileRequested(self.current(cx))),
            Entry::DataSource => self.open_engines(window, cx),
            Entry::Object(kind) => self.create_object(kind, window, cx),
        }
    }

    fn create_object(&mut self, kind: NewObject, window: &mut Window, cx: &mut Context<Self>) {
        let (source, schema) = (self.current(cx), self.target_schema(cx));
        if let (NewObject::Table, Some(schema)) = (kind, &schema) {
            let node = Node {
                source: source.key(),
                kind: ObjectKind::Schema,
                schema: schema.clone(),
                name: schema.clone(),
                routine: None,
            };
            let command = commands()
                .iter()
                .find(|command| command.id() == "new_table");
            if let Some(command) = command {
                self.run_command(command, &node, window, cx);
            }
            return;
        }
        let table = self.target_table(cx);
        // A materialized view takes an index too, but has no designer.
        if let (Some(part), Some(node)) = (designed(kind), table)
            && node.kind == ObjectKind::Table
        {
            let node = node.clone();
            return self.edit_table(&node, source, Some(part), cx);
        }
        let table = table.map(|node| node.name.as_str());
        let Some(script) = kind.template(source.engine(), schema.as_deref(), table) else {
            return;
        };
        let name = format!("new_{}", kind.title().to_lowercase().replace(' ', "_"));
        cx.emit(DdlAnswered {
            source,
            qualified_name: name.clone(),
            name,
            script: Ok(script),
        });
    }

    fn target_table(&self, cx: &App) -> Option<&Node> {
        let (root, id) = self.selected(cx)?;
        root.model.table_of(&id)
    }

    /// The selected node's schema, or the one the engine starts in, or the first shown.
    fn target_schema(&self, cx: &App) -> Option<String> {
        if let Some((root, id)) = self.selected(cx)
            && let Some(schema) = root.model.schema_of(&id)
        {
            return Some(schema.to_owned());
        }
        let root = self.current_root(cx)?;
        let source = root.backend.source().ok()?;
        let default = match source.engine {
            Engine::Postgres => "public",
            Engine::SqlServer => "dbo",
            Engine::Sqlite => "main",
            Engine::MySql | Engine::MariaDb | Engine::MongoDb | Engine::Redis => &source.database,
        };
        let mut shown = root.model.shown_schemas();
        let first = root.model.shown_schemas().next();
        let schema = shown.find(|name| *name == default).or(first);
        schema.map(str::to_owned)
    }
}

/// The part of a table the designer adds for `kind`.
fn designed(kind: NewObject) -> Option<Part> {
    match kind {
        NewObject::Column => Some(Part::Column),
        NewObject::PrimaryKey => Some(Part::Key),
        NewObject::ForeignKey => Some(Part::ForeignKey),
        NewObject::Index => Some(Part::Index),
        _ => None,
    }
}

/// What the popup lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Console,
    File,
    Object(NewObject),
    DataSource,
}

/// What can be created on `engine`, with what a table holds first when one is selected.
/// Without an engine there is no data source to create it in. A query file needs a project
/// that `keeps_files`.
fn entries(engine: Option<Engine>, on_table: bool, keeps_files: bool) -> Vec<Entry> {
    let mut kinds: Vec<NewObject> = engine.map_or_else(Vec::new, |engine| {
        let offered = |kind: &NewObject| kind.template(engine, None, None).is_some();
        NewObject::ALL.into_iter().filter(offered).collect()
    });
    if on_table {
        kinds.sort_by_key(|kind| !kind.is_in_table());
    }
    let objects = kinds.into_iter().map(Entry::Object);
    let queries = [Entry::Console]
        .into_iter()
        .chain(keeps_files.then_some(Entry::File));
    queries.chain(objects).chain([Entry::DataSource]).collect()
}

impl Entry {
    fn title(self) -> &'static str {
        match self {
            Self::Console => "Query console",
            Self::File => "Query file",
            Self::Object(kind) => kind.title(),
            Self::DataSource => "Data source",
        }
    }

    fn icon(self) -> IconName {
        let kind = match self {
            Self::Console => return IconName::SquareTerminal,
            Self::File => return IconName::FileCode,
            Self::DataSource => return IconName::Plug,
            Self::Object(kind) => kind,
        };
        match kind {
            NewObject::Table => IconName::Grid2x2Plus,
            NewObject::View => IconName::ScanEye,
            NewObject::MaterializedView => IconName::TableProperties,
            NewObject::Column => IconName::Columns3,
            NewObject::PrimaryKey => IconName::KeyRound,
            NewObject::ForeignKey => IconName::Link2,
            NewObject::Index => IconName::ListOrdered,
            NewObject::Check => IconName::Check,
            NewObject::Sequence => IconName::Hash,
            NewObject::Function | NewObject::Procedure => IconName::SquareFunction,
            NewObject::Trigger => IconName::Zap,
            NewObject::Schema => IconName::Layers,
            NewObject::Database => IconName::Database,
            NewObject::User => IconName::User,
            NewObject::Role => IconName::Users,
        }
    }

    fn item(self) -> CommandItem {
        let (title, icon) = (self.title(), self.icon());
        CommandItem::new()
            .label(title)
            .child(move |_, _| popup::list_row(Some(popup::list_icon(icon))).child(title))
    }
}

enum NewEvent {
    Picked(Entry),
    Dismiss,
}

/// A search field over the entries.
struct NewPopup {
    state: Entity<CommandState>,
    entries: Vec<Entry>,
    found: Vec<Entry>,
    /// Queries searched so far.
    searches: usize,
}

impl NewPopup {
    fn new(entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            state: cx.new(|cx| CommandState::new(window, cx)),
            found: entries.clone(),
            entries,
            searches: 0,
        }
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = query.trim().to_lowercase();
        let has = |entry: &Entry| entry.title().to_lowercase().contains(&query);
        self.found = self.entries.iter().copied().filter(has).collect();
        self.searches += 1;
        cx.notify();
    }

    /// Escape closes at once, where the list alone would first clear the query.
    fn dismiss(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(NewEvent::Dismiss);
    }
}

impl EventEmitter<NewEvent> for NewPopup {}

impl Focusable for NewPopup {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for NewPopup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (on_query, on_confirm) = (cx.entity().downgrade(), cx.entity().downgrade());
        let command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .max_h(LIST_HEIGHT)
            .placeholder("Search")
            .on_query(move |query, _, cx| {
                // Nothing to search once the popup is gone.
                let _ = on_query.update(cx, |this, cx| this.search(query, cx));
            })
            .on_confirm(move |index, _, cx| {
                let _ = on_confirm.update(cx, |this, cx| {
                    if let Some(entry) = this.found.get(index.row) {
                        cx.emit(NewEvent::Picked(*entry));
                    }
                });
            });
        let items = self.found.iter().map(|entry| entry.item());
        div().capture_action(cx.listener(Self::dismiss)).child(
            restart_highlight(command, self.searches).group(CommandGroup::new().items(items)),
        )
    }
}
