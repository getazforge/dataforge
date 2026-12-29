//! What happens around the panels: notices to show, a lost connection, and changes to
//! the saved data sources.

use gpui_kit::component::Root;
use gpui_kit::*;
use tokio::sync::oneshot;

use super::{Setup, Workspace, nothing_saved};
use crate::backend::{ActiveSource, Backend, PasswordRequest, profile_store};
use crate::editor_area::{EditorArea, SourcesApplied};
use crate::explorer::{Connection, DataSourcesRequested, ExplorerPanel, NewQueryFileRequested};
use crate::notifications::{self, Level, Notice, notify};
use crate::{password_prompt, source_label};

/// Stop with the workspace.
pub(super) struct Events {
    _notices: Subscription,
    _applied: Subscription,
    _data_sources: Subscription,
    _new_file: Subscription,
    _lost: Task<()>,
    _passwords: Task<()>,
}

pub(super) fn watch(
    setup: &Setup,
    explorer: &Entity<ExplorerPanel>,
    editors: &Entity<EditorArea>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Events {
    if let Some(config_dir) = &setup.config_dir {
        source_label::reload(&profile_store(config_dir, setup.secrets.clone()), cx);
    }
    let log = notifications::log(cx);
    let notices = cx.subscribe_in(&log, window, |_, _, notice: &Notice, window, cx| {
        notifications::show(notice, window, cx);
    });
    let applied = cx.subscribe_in(editors, window, |_, _, _: &SourcesApplied, window, cx| {
        // After an OK has closed the tab too.
        cx.defer_in(window, Workspace::connect_first_source);
    });
    let data_sources = cx.subscribe_in(
        explorer,
        window,
        |this, _, _: &DataSourcesRequested, window, cx| {
            this.editors
                .update(cx, |editors, cx| editors.open_data_sources(window, cx));
        },
    );
    let new_file = cx.subscribe_in(
        explorer,
        window,
        |this, _, _: &NewQueryFileRequested, window, cx| {
            this.editors
                .update(cx, |editors, cx| editors.new_query_file(window, cx));
        },
    );
    let backend = setup.backend.clone();
    let explorer = explorer.downgrade();
    let lost = cx.spawn(async move |_, cx| {
        loop {
            backend.connection_lost().await;
            // The explorer is gone only while the window closes.
            if explorer
                .update(cx, |explorer, cx| {
                    connection_lost(explorer, backend.source_name(), cx)
                })
                .is_err()
            {
                return;
            }
        }
    });
    Events {
        _notices: notices,
        _applied: applied,
        _data_sources: data_sources,
        _new_file: new_file,
        _lost: lost,
        _passwords: ask_passwords(setup.backend.clone(), window, cx),
    }
}

/// Asks for the passwords the sessions need, one at a time.
fn ask_passwords(backend: Backend, window: &mut Window, cx: &mut Context<Workspace>) -> Task<()> {
    cx.spawn_in(window, async move |_, cx| {
        while let Some(PasswordRequest { source, reply }) = backend.password_request().await {
            let (answer, answered) = oneshot::channel();
            let asked = cx.update(|window, cx| {
                let answer = move |password, _: &mut Window, _: &mut App| {
                    // Not waited for only while the window closes.
                    let _ = answer.send(password);
                };
                password_prompt::ask(source.into(), "Connect", answer, window, cx);
            });
            if asked.is_err() {
                return;
            }
            // The session may have been given up meanwhile, with its console.
            let _ = reply.send(answered.await.ok().flatten());
        }
    })
}

/// Says once that an open connection is gone. A source that never connected says so in
/// the explorer.
fn connection_lost(explorer: &mut ExplorerPanel, source: String, cx: &mut Context<ExplorerPanel>) {
    if explorer.connection() != Connection::Open {
        return;
    }
    explorer.connection_lost(cx);
    let this = cx.weak_entity();
    let notice = Notice::new(Level::Error, "Connection lost")
        .detail(source)
        .action("Reconnect", move |_, cx| {
            // The explorer is gone only with its project.
            let _ = this.update(cx, |explorer, cx| explorer.reconnect(cx));
        });
    notify(notice, cx);
}

impl Setup {
    /// Takes the first data source ever saved, when there was none before. Another change
    /// to the sources is taken at the next start.
    pub fn take_first_source(&mut self) -> bool {
        if !nothing_saved(&self.backend) {
            return false;
        }
        let Ok(source) =
            ActiveSource::first_saved(self.config_dir.as_deref(), self.secrets.clone())
        else {
            return false;
        };
        match Backend::start(Ok(source)) {
            Ok(backend) => self.backend = backend,
            Err(error) => {
                eprintln!("the first data source waits for the next start: {error}");
                return false;
            }
        }
        true
    }
}

impl Workspace {
    /// Opens the project again on the first data source, once one is saved.
    pub(super) fn connect_first_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The project may have been closed with the same answer that saved the source.
        if !self.is_shown(window, cx) || !self.setup.take_first_source() {
            return;
        }
        if let Some(saving) = &self.saving {
            saving.now(cx);
        }
        let setup = self.setup.clone();
        let project = self.project.to_string();
        let shows_data_sources = self.editors.read(cx).shows_data_sources();
        window.replace_root(cx, |window, cx| {
            let view = cx.new(|cx| Workspace::new(setup, project, window, cx));
            if shows_data_sources {
                let editors = view.read(cx).editors.clone();
                editors.update(cx, |editors, cx| editors.open_data_sources(window, cx));
            }
            Root::new(view, window, cx)
        });
    }

    fn is_shown(&self, window: &Window, cx: &Context<Self>) -> bool {
        let root = window.root::<Root>().flatten();
        root.is_some_and(|root| root.read(cx).view().entity_id() == cx.entity_id())
    }
}
