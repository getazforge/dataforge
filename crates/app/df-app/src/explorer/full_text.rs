//! Full-text search: the dialog that looks for a text in the rows of the tables chosen,
//! one after another, and opens those it is in.

mod view;

use df_core::ObjectKind;
use df_core::grid::full_text::{TextFound, TextQuery};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::ExplorerPanel;
use super::model::Node;
use crate::backend::Backend;
use crate::output::{OutputPanel, TableName};

const WIDTH: Pixels = px(720.);

impl ExplorerPanel {
    /// Opens the search of an object's rows, or of all the tables of a schema.
    pub(super) fn search_text(
        &mut self,
        node: &Node,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.touch(node.source, cx);
        let tables = match node.kind {
            ObjectKind::Schema => self.tables_of(node),
            _ => vec![node.name.clone()],
        };
        let (schema, output) = (node.schema.clone(), self.output.clone());
        let view = cx.new(|cx| FullText::new(backend, output, schema, tables, window, cx));
        let content = view.clone();
        let title = SharedString::from(format!("Search {}", node.name));
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(WIDTH)
                .title(title.clone())
                // Enter starts the search.
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
        view.focus_handle(cx).focus(window, cx);
        let opened = cx.subscribe_in(&view, window, move |_, _, _: &Opened, window, cx| {
            window.close_dialog_by_id(dialog, cx);
        });
        self.confirmation = Some(super::OpenConfirmation { _events: opened });
    }

    /// Searches the selected object, or the schema the selection is in.
    pub fn search_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = df_core::keymap::Action::FullTextSearch.id();
        if self.selected_node(cx).is_some() {
            return self.run_on_selected(id, window, cx);
        }
        let schema = self.selected(cx).and_then(|(root, id)| {
            let schema = root.model.schema_of(&id)?;
            root.model.node(&super::model::schema_id(schema)).cloned()
        });
        if let Some(schema) = schema {
            self.run_by_id(id, &schema, window, cx);
        }
    }

    /// What keeps rows of its own in the schema: a view only repeats those of its tables.
    fn tables_of(&self, schema: &Node) -> Vec<String> {
        let listed = self.listed(schema.source);
        let mut listed = listed.filter(|(name, _)| *name == schema.schema);
        let Some((_, objects)) = listed.next() else {
            return Vec::new();
        };
        let tables = objects.tables.iter().map(|table| &table.name);
        tables.chain(&objects.materialized_views).cloned().collect()
    }
}

/// The rows found were opened.
struct Opened;

struct Table {
    name: String,
    chosen: bool,
    state: State,
}

enum State {
    /// Not searched for the text there is now.
    Idle,
    Searching,
    Searched(Option<TextFound>),
    Failed(SharedString),
}

struct FullText {
    backend: Backend,
    output: Entity<OutputPanel>,
    schema: String,
    text: Entity<InputState>,
    match_case: bool,
    tables: Vec<Table>,
    /// Goes through the tables; none once it has been through them.
    search: Option<Task<()>>,
    _enter: Subscription,
    _closed: Subscription,
}

impl FullText {
    fn new(
        backend: Backend,
        output: Entity<OutputPanel>,
        schema: String,
        tables: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| InputState::new(window, cx));
        let tables = tables.into_iter().map(|name| Table {
            name,
            chosen: true,
            state: State::Idle,
        });
        Self {
            _enter: cx.subscribe(&text, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.start(cx),
                // The button follows the text.
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            // Nobody waits for the rest.
            _closed: cx.on_release(|this, _| {
                if this.search.is_some() {
                    this.backend.stop_search();
                }
            }),
            backend,
            output,
            schema,
            text,
            match_case: false,
            tables: tables.collect(),
            search: None,
        }
    }

    fn can_start(&self, cx: &App) -> bool {
        !self.text.read(cx).value().is_empty() && self.tables.iter().any(|table| table.chosen)
    }

    /// Searches the tables chosen, from the first.
    fn start(&mut self, cx: &mut Context<Self>) {
        if !self.can_start(cx) {
            return;
        }
        self.stop(cx);
        let query = TextQuery {
            text: self.text.read(cx).value().to_string(),
            match_case: self.match_case,
        };
        for table in &mut self.tables {
            table.state = State::Idle;
        }
        self.search = Some(cx.spawn(async move |this, cx| {
            let mut from = 0;
            loop {
                // The dialog may have been closed.
                let next = this.update(cx, |this, cx| this.next(from, &query, cx));
                let Ok(Some((ix, answer))) = next else {
                    return;
                };
                let answer = answer.await;
                let _ = this.update(cx, |this, cx| {
                    this.tables[ix].state = match answer {
                        Ok(found) => State::Searched(found),
                        Err(error) => State::Failed(error.into()),
                    };
                    cx.notify();
                });
                from = ix + 1;
            }
        }));
        cx.notify();
    }

    /// Asks for the next table chosen, at `from` or after it. Without one the search ends.
    fn next(
        &mut self,
        from: usize,
        query: &TextQuery,
        cx: &mut Context<Self>,
    ) -> Option<(
        usize,
        impl Future<Output = Result<Option<TextFound>, String>> + use<>,
    )> {
        cx.notify();
        let mut rest = self.tables.iter().skip(from);
        let Some(ix) = rest.position(|table| table.chosen) else {
            self.search = None;
            return None;
        };
        let ix = from + ix;
        let table = &mut self.tables[ix];
        table.state = State::Searching;
        let answer = self
            .backend
            .search_text(query.clone(), &self.schema, &table.name);
        Some((ix, answer))
    }

    /// Leaves the tables that were not reached as they are.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.search.take().is_none() {
            return;
        }
        self.backend.stop_search();
        for table in &mut self.tables {
            if matches!(table.state, State::Searching) {
                table.state = State::Idle;
            }
        }
        cx.notify();
    }

    /// Opens the rows of the table that have the text.
    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        let table = &self.tables[ix];
        let State::Searched(Some(found)) = &table.state else {
            return;
        };
        let to = TableName {
            source: self.backend.clone(),
            schema: self.schema.clone(),
            table: table.name.clone(),
        };
        let filter = found.filter.clone();
        self.output
            .update(cx, |output, cx| output.open_filtered(to, filter, cx));
        cx.emit(Opened);
    }
}

impl EventEmitter<Opened> for FullText {}

impl Focusable for FullText {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}
