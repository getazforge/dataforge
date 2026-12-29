//! The explorer of a store of keys: one database at a time, its keys by pattern, a page
//! at a time.

#[cfg(test)]
mod tests;
mod view;

use df_core::keys::KeyList;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::backend::{Backend, KeyAt, KeySearch};
use crate::output::OutputPanel;

/// The database of a data source that names none.
const DEFAULT_DATABASE: &str = "0";

pub struct KeysPanel {
    backend: Backend,
    output: Entity<OutputPanel>,
    /// The databases to choose from; `None` until the server answers.
    databases: Option<Result<Vec<String>, SharedString>>,
    database: String,
    pattern: Entity<InputState>,
    /// The pattern the keys on screen match, whatever is typed since.
    searched: String,
    list: KeyList,
    loading: bool,
    /// Why the last page is missing.
    error: Option<SharedString>,
    /// The key opened last.
    selected: Option<Vec<u8>>,
    /// Bumped by each search, so that answers to an older one are dropped.
    generation: u64,
    _enter: Subscription,
}

/// The database to show first: the data source's own.
fn initial_database(of_source: &str) -> &str {
    match of_source {
        "" => DEFAULT_DATABASE,
        database => database,
    }
}

impl KeysPanel {
    /// Asks for nothing until it is given the databases.
    pub fn new(
        backend: Backend,
        output: Entity<OutputPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder("*"));
        let enter = cx.subscribe(&pattern, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.searched = input.read(cx).value().to_string();
                this.search(cx);
            }
        });
        let database = backend
            .source()
            .map_or(String::new(), |source| source.database);
        let database = initial_database(&database).to_owned();
        Self {
            backend,
            output,
            databases: None,
            database,
            pattern,
            searched: String::new(),
            list: KeyList::default(),
            loading: false,
            error: None,
            selected: None,
            generation: 0,
            _enter: enter,
        }
    }

    /// Takes the databases as just listed, and lists the keys again.
    pub fn set_databases(
        &mut self,
        databases: Result<Vec<String>, String>,
        cx: &mut Context<Self>,
    ) {
        let listed = databases.is_ok();
        self.databases = Some(databases.map_err(SharedString::from));
        if listed {
            self.search(cx);
        }
        cx.notify();
    }

    fn choose_database(&mut self, database: String, cx: &mut Context<Self>) {
        self.database = database;
        self.selected = None;
        self.search(cx);
    }

    /// Lists the keys from the start.
    fn search(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.list = KeyList::default();
        self.read_page(0, cx);
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if let Some(cursor) = self.list.next().filter(|_| !self.loading) {
            self.read_page(cursor, cx);
        }
    }

    fn read_page(&mut self, cursor: u64, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        let page = self.backend.keys(KeySearch {
            database: self.database.clone(),
            pattern: self.searched.clone(),
            cursor,
        });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let page = page.await;
            // The explorer is gone only while the window closes.
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match page {
                    Ok(page) => this.list.add(page),
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the key at `ix` of the list in the output dock.
    fn open(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.list.keys().get(ix) else {
            return;
        };
        let at = KeyAt {
            database: self.database.clone(),
            key: entry.key.clone(),
        };
        self.selected = Some(entry.key.clone());
        self.output.update(cx, |output, cx| {
            output.open_key(self.backend.clone(), at, cx)
        });
        cx.notify();
    }
}
