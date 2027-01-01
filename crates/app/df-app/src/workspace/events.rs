//! What happens around the panels: notices to show, passwords to ask for, and what the
//! explorer wants of the other panels.

use gpui_kit::*;
use tokio::sync::oneshot;

use super::{Setup, Workspace};
use crate::backend::{PasswordRequest, Sources};
use crate::explorer::{
    AddDataSourceRequested, CompareRequested, DataSourcesRequested, DesignerRequested,
    DiagramRequested, DisconnectRequested, ExplorerPanel, NewQueryFileRequested, NewQueryRequested,
    SourceChangeRequested, UsagesRequested,
};
use crate::notifications::{self, Notice};
use crate::output::{Opened, OutputPanel};
use crate::{password_prompt, source_label};

/// Stop with the workspace.
pub(super) struct Events {
    _usages: Subscription,
    /// The output dock shows what is opened in it.
    _output: Subscription,
    _notices: Subscription,
    _data_sources: Subscription,
    _disconnect: Subscription,
    _new_query: Subscription,
    _add_data_source: Subscription,
    _change_source: Subscription,
    _new_file: Subscription,
    _designer: Subscription,
    _diagram: Subscription,
    _structure: Subscription,
    _passwords: Task<()>,
}

pub(super) fn watch(
    setup: &Setup,
    explorer: &Entity<ExplorerPanel>,
    output: &Entity<OutputPanel>,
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
        |this, _, requested: &DataSourcesRequested, _, cx| {
            this.windows
                .update(cx, |windows, cx| windows.edit_data_source(&requested.0, cx));
        },
    );
    let new_query = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &NewQueryRequested, window, cx| {
            this.editors.update(cx, |editors, cx| {
                editors.open_console_on(requested.0.clone(), window, cx)
            });
        },
    );
    let add_data_source = cx.subscribe_in(
        explorer,
        window,
        |this, _, request: &AddDataSourceRequested, _, cx| {
            this.windows
                .update(cx, |windows, cx| windows.add_data_source(request.0, cx));
        },
    );
    let change_source = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &SourceChangeRequested, window, cx| {
            this.windows.update(cx, |windows, cx| {
                windows.change_source(requested.source, &requested.change, window, cx)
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
    let designer = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &DesignerRequested, _, cx| {
            this.windows
                .update(cx, |windows, cx| windows.open_designer(requested, cx));
        },
    );
    let diagram = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &DiagramRequested, window, cx| {
            this.editors.update(cx, |editors, cx| {
                editors.open_diagram(requested, window, cx)
            });
        },
    );
    let structure = cx.subscribe_in(
        explorer,
        window,
        |this, _, requested: &CompareRequested, _, cx| {
            this.windows
                .update(cx, |windows, cx| windows.compare_structure(requested, cx));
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
    let output = cx.subscribe_in(output, window, |this, _, _: &Opened, window, cx| {
        this.editors
            .update(cx, |editors, cx| editors.show_output_dock(window, cx));
    });
    Events {
        _output: output,
        _usages: usages,
        _notices: notices,
        _data_sources: data_sources,
        _new_file: new_file,
        _designer: designer,
        _diagram: diagram,
        _structure: structure,
        _disconnect: disconnect,
        _new_query: new_query,
        _add_data_source: add_data_source,
        _change_source: change_source,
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
        while let Some(request) = requests.recv().await {
            let PasswordRequest {
                kind,
                source,
                reply,
            } = request;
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
                password_prompt::ask(kind, source.into(), "Connect", answer, window, cx);
            });
            if asked.is_err() {
                return;
            }
            // The session may have been given up meanwhile, with its console.
            let _ = reply.send(answered.await.ok().flatten());
        }
    })
}
