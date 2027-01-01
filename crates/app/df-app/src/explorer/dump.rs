//! "Dump" of a schema, or of the database that holds the schemas, and "Restore" into it.

use df_core::commands::Command;
use df_core::dump::{RestoreOptions, Script, dump_tools};
use df_driver_api::Engine;
use gpui_kit::component::WindowExt;
use gpui_kit::*;

use super::actions::{OpenConfirmation, Run};
use super::confirm::{ConfirmEvent, ConfirmView};
use super::model::Kind;
use super::{ExplorerPanel, Root};
use crate::backend::{Backend, SourceKey};
use crate::dialog::open_dialog;
use crate::dump::{self, DumpOf};
use crate::production;

/// Whether `command` also runs on a database that is not a node of its own.
pub fn runs_on_database(command: &Command) -> bool {
    matches!(Run::of(command), Some(Run::Dump | Run::Restore))
}

impl ExplorerPanel {
    /// The source whose database the item `id` stands for, when it can be dumped.
    pub(super) fn database(&self, id: &str) -> Option<SourceKey> {
        let (root, id) = self.located(id)?;
        let dumped = !dump_tools(root.backend.engine()).is_empty();
        (dumped && root.model.kind(&id) == Kind::Database).then(|| root.backend.key())
    }

    /// [`Self::database`] of the selected item.
    pub fn selected_database(&self, cx: &App) -> Option<SourceKey> {
        self.database(&self.tree.read(cx).selected_item()?.id)
    }

    /// Runs a command that [`runs_on_database`] on the whole database of `source`.
    pub fn run_on_database(
        &mut self,
        command: &Command,
        source: SourceKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Run::of(command) {
            Some(Run::Dump) => self.dump(source, None, window, cx),
            Some(Run::Restore) => self.restore(source, None, window, cx),
            _ => {}
        }
    }

    /// Asks how to dump `schema`, or the whole database.
    pub(super) fn dump(
        &self,
        source: SourceKey,
        schema: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(root) = self.root(source) else {
            return;
        };
        let mut schemas: Vec<String> = root.model.schema_names().map(str::to_owned).collect();
        // A bookmarked one can be dumped before its source has listed any.
        schemas.extend(schema.clone().filter(|schema| !schemas.contains(schema)));
        let of = DumpOf {
            source: root.backend.clone(),
            schemas,
            schema,
        };
        dump::open(of, self.output.clone(), window, cx);
    }

    /// Asks what to restore into the database, which on MySQL is the `schema`.
    pub(super) fn restore(
        &self,
        source: SourceKey,
        schema: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.root(source).map(|root: &Root| root.backend.clone()) else {
            return;
        };
        let database = match schema {
            Some(schema) if backend.engine() != Engine::Postgres => schema,
            _ => backend
                .source()
                .map(|source| source.database)
                .unwrap_or_default(),
        };
        let (explorer, into) = (cx.weak_entity(), backend.clone());
        let run = move |options, command_line, window: &mut Window, cx: &mut App| {
            // The explorer is gone only while the window closes.
            let _ = explorer.update(cx, |explorer, cx| {
                explorer.confirm_restore(into.clone(), options, command_line, window, cx);
            });
        };
        dump::open_restore(backend, database, run, window, cx);
    }

    /// Asks before the restore writes into the database.
    fn confirm_restore(
        &mut self,
        backend: Backend,
        options: RestoreOptions,
        command_line: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = backend.source_name();
        // A script that connects goes there, and not into the database chosen.
        let connected = options.script.as_ref().map(Script::databases);
        let databases = match connected {
            Some(databases) if !databases.is_empty() => databases,
            _ => std::slice::from_ref(&options.database),
        };
        let last = databases.last().cloned().unwrap_or_default();
        let production = production::is_production(&source, cx);
        let title = format!("Restore into {} on {source}?", databases.join(", "));
        let shown = command_line.clone();
        let view = cx.new(|cx| ConfirmView::restore(shown, last, production, window, cx));
        let dialog = open_dialog(title.into(), &view, window, cx);
        let events = cx.subscribe_in(&view, window, move |this, _, event, window, cx| {
            // It is followed in the output, so there is nothing to stop here.
            let ConfirmEvent::Run = event else {
                return;
            };
            window.close_dialog_by_id(dialog, cx);
            let (explorer, source) = (cx.weak_entity(), backend.key());
            let ended = move |cx: &mut App| {
                // The explorer is gone only while the window closes.
                let _ = explorer.update(cx, |explorer, cx| explorer.refresh(source, cx));
            };
            let (options, command_line) = (options.clone(), command_line.clone());
            dump::start_restore(&backend, options, command_line, &this.output, ended, cx);
        });
        self.confirmation = Some(OpenConfirmation { _events: events });
    }
}
