//! The settings window: the pages of the settings table on the left, the chosen page's
//! settings on the right. A change is saved at once, and the whole app follows it.

mod ai_access;
mod csv;
mod fields;
mod passwords;
mod preview;
mod shortcuts;
#[cfg(test)]
mod tests;
mod view;

use std::sync::Arc;

use df_core::Settings;
use df_core::connection::{PasswordStorage, ProfileStore, SecretKind};
use df_core::settings::{Setting, settings};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::preferences;
use ai_access::AiSources;
use csv::CsvPage;
use fields::Fields;
use passwords::Passwords;
use preview::Preview;
use shortcuts::Shortcuts;

/// How a data source's secret is kept was changed, and written.
#[derive(Clone)]
pub struct StorageChanged {
    pub source: String,
    pub kind: SecretKind,
    pub storage: PasswordStorage,
}

/// The pages that show no setting, but what is kept with each data source.
const PASSWORDS: &str = "Passwords";
const AI_ACCESS: &str = "AI access";

pub struct SettingsPanel {
    page: &'static str,
    search: Entity<InputState>,
    fields: Fields,
    csv: CsvPage,
    preview: Preview,
    passwords: Passwords,
    ai_sources: AiSources,
    shortcuts: Shortcuts,
    /// Why the last change was not saved, and the setting it was to.
    error: Option<(&'static str, SharedString)>,
    focus_handle: FocusHandle,
    _search_events: Subscription,
    _activation: Subscription,
}

impl SettingsPanel {
    pub fn new(
        store: Option<Arc<ProfileStore>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let search_events = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.searched(cx);
            }
        });
        // What the data sources window wrote meanwhile shows.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.passwords.load();
                this.ai_sources.load();
                cx.notify();
            }
        });
        Self {
            page: pages("").first().copied().unwrap_or_default(),
            search,
            fields: Fields::new(window, cx),
            csv: CsvPage::new(window, cx),
            preview: Preview::new(window, cx),
            passwords: Passwords::new(store.clone()),
            ai_sources: AiSources::new(store),
            shortcuts: Shortcuts::new(window, cx),
            error: None,
            focus_handle: cx.focus_handle(),
            _search_events: search_events,
            _activation: activation,
        }
    }

    /// The pages listed now.
    fn found(&self, cx: &App) -> Vec<&'static str> {
        pages(&self.search.read(cx).value())
    }

    /// Shows `page`, whatever the search had left out.
    pub fn show_page(&mut self, page: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        cx.notify();
    }

    /// Shows the first page found, unless the one shown is among them.
    fn searched(&mut self, cx: &mut Context<Self>) {
        let found = self.found(cx);
        if let Some(first) = found.first()
            && !found.contains(&self.page)
        {
            self.page = first;
        }
        cx.notify();
    }

    /// Saves the setting's new value; when that fails it stays as it was, and why shows.
    fn change(
        &mut self,
        key: &'static str,
        value: impl Into<serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let set = |settings: &mut Settings| settings.set(key, value).map_err(|e| e.to_string());
        self.try_save(key, set, cx);
    }

    /// Saves what `change` does to the settings, which is about `key`.
    fn try_save(
        &mut self,
        key: &'static str,
        change: impl FnOnce(&mut Settings) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = preferences::get(cx).clone();
        let saved = change(&mut changed).and_then(|()| preferences::save(changed, cx));
        self.error = saved.err().map(|error| (key, error.into()));
        cx.notify();
    }
}

/// The pages whose name, or the label of one of whose settings, contains `query`,
/// ignoring case. An empty query finds every page.
fn pages(query: &str) -> Vec<&'static str> {
    let mut pages = Vec::new();
    for setting in settings() {
        if finds(query, setting) && !pages.contains(&setting.page) {
            pages.push(setting.page);
        }
    }
    let others = [PASSWORDS, AI_ACCESS];
    pages.extend(others.into_iter().filter(|page| contains(page, query)));
    pages
}

/// The settings of `page` that `query` finds; all of them when it finds the page itself.
fn found_on(page: &str, query: &str) -> impl Iterator<Item = &'static Setting> {
    settings()
        .iter()
        .filter(move |setting| setting.page == page && finds(query, setting))
}

fn finds(query: &str, setting: &Setting) -> bool {
    contains(setting.page, query) || contains(setting.label, query)
}

fn contains(text: &str, query: &str) -> bool {
    text.to_lowercase().contains(&query.trim().to_lowercase())
}
