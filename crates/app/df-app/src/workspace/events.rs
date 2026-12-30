//! What happens around the panels: notices to show, passwords to ask for, and what the
//! explorer wants of the other panels.

use gpui_kit::component::dock::{DockArea, DockEvent};
use gpui_kit::*;
use tokio::sync::oneshot;

use super::{Setup, Workspace};
use crate::backend::{PasswordRequest, Sources};
use crate::explorer::{
    DataSourcesRequested, DisconnectRequested, ExplorerPanel, NewQueryFileRequested,
    NewTableRequested, UsagesRequested,
};
use crate::notifications::{self, Notice};
use crate::output::{Opened, OutputPanel};
use crate::{password_prompt, source_label};

/// Stop with the workspace.
pub(super) struct Events {
    _usages: Subscription,
    /// The output dock hides and comes back with the tabs, and shows what is opened in it.
    _output: [Subscription; 2],
    _notices: Subscription,
    _data_sources: Subscription,
    _disconnect: Subscription,
    _new_file: Subscription,
    _new_table: Subscription,
    _passwords: Task<()>,
}

pub(super) fn watch(
    setup: &Setup,
    explorer: &Entity<ExplorerPanel>,
    output: &Entity<OutputPanel>,
    dock_area: &Entity<DockArea>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Events {
    if let Some(store) = setup.sources.read(cx).store().cloned() {
        source_label::reload(&store, cx);
    }
    let log = notifications::log(cx);
    let notices = cx.subscribe_in(&log, window, |_, _, notice: &Notice, window, cx| {
        notifications::show(notice, window, cx);
    });
    let data_sources = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &DataSourcesRequested, window, cx| {
            this.editors.update(cx, |editors, cx| {
                editors.edit_data_source(&requested.0, window, cx)
            });
        },
    );
    let disconnect = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &DisconnectRequested, window, cx| {
            this.editors.update(cx, |editors, cx| {
                editors.disconnect(requested.0, window, cx)
            });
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
    let new_table = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &NewTableRequested, window, cx| {
            this.editors.update(cx, |editors, cx| {
                editors.open_designer(requested.backend.clone(), &requested.schema, window, cx)
            });
        },
    );
    let usages = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &UsagesRequested, window, cx| {
            this.editors.update(cx, |editors, cx| {
                editors.find_usages(&requested.0, window, cx)
            });
        },
    );
    let output = [
        cx.subscribe_in(dock_area, window, |this, _, event, window, cx| {
            if matches!(event, DockEvent::LayoutChanged) {
                this.editors
                    .update(cx, |editors, cx| editors.fit_output(window, cx));
            }
        }),
        cx.subscribe_in(output, window, |this, _, _: &Opened, window, cx| {
            this.editors
                .update(cx, |editors, cx| editors.show_output_dock(window, cx));
        }),
    ];
    Events {
        _output: output,
        _usages: usages,
        _notices: notices,
        _data_sources: data_sources,
        _new_file: new_file,
        _new_table: new_table,
        _disconnect: disconnect,
        _passwords: ask_passwords(&setup.sources, window, cx),
    }
}

/// Asks for the passwords the sessions need, one at a time.
fn ask_passwords(
    sources: &Entity<Sources>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Task<()> {
    let requests = sources.read(cx).password_requests();
    cx.spawn_in(window, async move |_, cx| {
        let mut requests = requests.lock().await;
        while let Some(PasswordRequest { source, reply }) = requests.recv().await {
            // Its session has been given up while another was asked about.
            if reply.is_closed() {
                continue;
            }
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
