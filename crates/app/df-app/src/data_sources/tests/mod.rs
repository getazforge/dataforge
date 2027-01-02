mod ai_access;
mod closing_window;
mod connecting;
mod ddl;
mod editing;
mod exposure;
mod labels;
mod leaving;
mod order;
mod password;
mod paste;
mod properties;
mod sections;
mod ssh;
mod trusted;
mod url;
mod window;

use std::sync::Arc;

use df_core::connection::{PasswordStorage, ProfileStore, SavedProfile};
use df_driver_api::{ConnectionConfig, Engine};
use forge_secrets::{MemoryStore, SecretStore};
use gpui_kit::component::WindowExt;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{ElementId, Entity, Focusable, Role, TestAppContext, VisualTestContext};

use super::DataSourcesPanel;
use super::form::Field;
use crate::backend::Backend;
use crate::saved_tabs::DEFAULT_PROJECT;
use crate::windows::tests::window_called;
use crate::workspace::Workspace;
use crate::workspace::tests::{Folder, open_in};

const TITLE: &str = "Data sources";

pub(super) fn open<'a>(
    folder: &Folder,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_on(folder, Arc::new(MemoryStore::default()), cx)
}

/// The data sources window, keeping passwords in `secrets`.
pub(super) fn open_on<'a>(
    folder: &Folder,
    secrets: Arc<dyn SecretStore>,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_in(Backend::disconnected(), Some(folder.0.clone()), cx);
    workspace.update(cx, |workspace, cx| {
        workspace
            .sources()
            .update(cx, |sources, _| sources.set_store(&folder.0, secrets));
    });
    click("open-data-sources", cx);
    (workspace, sources_window(cx))
}

/// The data sources window, in front.
pub(crate) fn sources_window(cx: &mut TestAppContext) -> &'static mut VisualTestContext {
    let window = window_called(TITLE, cx).expect("the window is open");
    let window = window.into_mut();
    // Focus listeners only run in the active window.
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    window
}

pub(crate) fn sources_open(cx: &mut TestAppContext) -> bool {
    window_called(TITLE, cx).is_some()
}

fn main_window(cx: &mut TestAppContext) -> &'static mut VisualTestContext {
    let window = window_called(DEFAULT_PROJECT, cx).expect("the window is open");
    window.into_mut()
}

/// Asks the data sources window to close.
fn close(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
}

pub(super) fn store(folder: &Folder) -> ProfileStore {
    ProfileStore::new(folder.0.join("profiles"), Arc::new(MemoryStore::default()))
}

/// The configurations on disk, by name.
pub(super) fn on_disk(folder: &Folder) -> Vec<ConnectionConfig> {
    let saved = store(folder).load_all().expect("the profiles load");
    saved
        .into_iter()
        .map(|saved| saved.profile.config)
        .collect()
}

pub(super) fn names_on_disk(folder: &Folder) -> Vec<String> {
    on_disk(folder)
        .into_iter()
        .map(|config| config.name)
        .collect()
}

pub(crate) fn click(id: impl Into<ElementId>, cx: &mut VisualTestContext) {
    let id = id.into();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

pub(crate) fn shows(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> bool {
    let id = id.into();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

pub(crate) fn label(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> Option<String> {
    let id = id.into();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id)?.label().map(str::to_owned)
    })
}

pub(crate) fn type_text(text: &str, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

/// Replaces what `field` holds by typing `text` in it.
pub(super) fn fill(field: Field, text: &str, cx: &mut VisualTestContext) {
    click(field.id(), cx);
    cx.simulate_keystrokes("secondary-a");
    if text.is_empty() {
        cx.simulate_keystrokes("backspace");
    }
    type_text(text, cx);
}

/// What the data sources window shows.
pub(super) fn panel(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<DataSourcesPanel> {
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        let windows = workspace.windows().read(cx);
        windows.data_sources().expect("the window is open").clone()
    })
}

/// What the name and the General inputs hold, in the order of [`Field::ALL`].
pub(super) fn form(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> [String; 6] {
    let general: [Field; 6] = std::array::from_fn(|ix| Field::ALL[ix]);
    panel(workspace, cx).read_with(cx, |panel, cx| {
        general.map(|field| panel.inputs.text(field, cx))
    })
}

/// Whether what is typed goes to the form's Name field.
pub(crate) fn name_is_focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let windows = workspace.read(cx).windows().read(cx);
        let panel = windows.data_sources().expect("the window is open");
        panel
            .read(cx)
            .inputs
            .get(Field::Name)
            .focus_handle(cx)
            .is_focused(window)
    })
}

/// The names in the list.
pub(crate) fn listed(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        (0..)
            .map_while(|row: usize| window.try_find(("data-source", row)))
            .map(|row| row.label().expect("a row is named").to_owned())
            .collect()
    })
}

/// The engines the picker offers.
pub(crate) fn offered(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::ListBoxOption)
            .iter()
            .map(|row| row.label().expect("a row is named").to_owned())
            .collect()
    })
}

/// Adds a data source of the first engine `query` finds.
pub(super) fn add(query: &str, cx: &mut VisualTestContext) {
    click("source-add", cx);
    type_text(query, cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

pub(super) fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.has_active_dialog(cx))
}

/// A saved PostgreSQL profile for each name.
pub(super) fn save(folder: &Folder, names: &[&str]) {
    let store = store(folder);
    for name in names {
        let saved = SavedProfile {
            profile: df_core::ConnectionProfile {
                config: ConnectionConfig {
                    name: (*name).to_owned(),
                    engine: Engine::Postgres,
                    host: "db".to_owned(),
                    host_addr: None,
                    port: 5432,
                    database: "shop".to_owned(),
                    user: Some("audit".to_owned()),
                    read_only: true,
                    ssl_mode: Default::default(),
                    properties: Vec::new(),
                    trusted_certificate: None,
                },
                password: None,
                application_name: None,
                ssh: None,
                ddl: None,
            },
            storage: PasswordStorage::Never,
            ai_access: Default::default(),
        };
        store.save(&saved, None).expect("the profile is written");
    }
}
