//! Dumping and restoring a source with its engine's own tools. Whoever drops the answer ends
//! the tool.

use std::future::Future;

use df_core::CoreError;
use df_core::connection::Asked;
use df_core::dump::{self, DumpOptions, RestoreOptions, Script, ToolRun};
use tokio::sync::mpsc;

use super::command::Reply;
use super::{Backend, BrowseCommand, Core, worker::answer};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolJob {
    Dump(DumpOptions),
    Restore(RestoreOptions),
}

#[derive(Debug)]
pub struct ToolRequest {
    pub job: ToolJob,
    /// Takes each line the tool writes.
    pub messages: mpsc::UnboundedSender<String>,
}

impl Backend {
    /// Answers with the run of the tool, also when the tool failed.
    pub fn run_tool(
        &self,
        request: ToolRequest,
    ) -> impl Future<Output = Result<ToolRun, String>> + use<> {
        self.browse(move |reply| BrowseCommand::RunTool(request, reply))
    }

    /// The command line of a job, or why it is refused.
    pub fn tool_command(
        &self,
        job: ToolJob,
    ) -> impl Future<Output = Result<String, String>> + use<> {
        self.browse(move |reply| BrowseCommand::ToolCommand(job, reply))
    }

    /// The script a restore hands to its tool, if it does, or why it is refused.
    pub fn read_script(
        &self,
        options: RestoreOptions,
    ) -> impl Future<Output = Result<Option<Script>, String>> + use<> {
        self.browse(move |reply| BrowseCommand::ReadScript(options, reply))
    }
}

impl Core {
    pub(super) fn tool_command(&self, job: &ToolJob) -> Result<String, CoreError> {
        let profile = &self.source().saved.profile;
        match job {
            ToolJob::Dump(options) => dump::command_line(profile, options),
            ToolJob::Restore(options) => dump::restore_command_line(profile, options),
        }
    }

    pub(super) async fn read_script(
        &self,
        options: RestoreOptions,
        mut reply: Reply<Option<Script>>,
    ) {
        tokio::select! {
            script = dump::read_script(self.config().engine, &options) => answer(reply, script),
            () = reply.closed() => {}
        }
    }

    pub(super) async fn run_tool(&self, request: ToolRequest, mut reply: Reply<ToolRun>) {
        // Boxed, as a session's opening is.
        let run = Box::pin(self.tool_run(request));
        tokio::select! {
            run = run => answer(reply, run),
            () = reply.closed() => {}
        }
    }

    async fn tool_run(&self, request: ToolRequest) -> Result<ToolRun, CoreError> {
        let ToolRequest { job, messages } = request;
        let source = self.source();
        let saved = source.current();
        let mut typed = self.typed_secrets(&source, &saved).await?;
        let ran = async |secrets| {
            let mut tell = |line: &str| {
                // Nobody reads them once the window closes.
                let _ = messages.send(line.to_owned());
            };
            let profile = &saved.profile;
            match &job {
                ToolJob::Dump(options) => dump::dump(profile, &secrets, options, &mut tell).await,
                ToolJob::Restore(options) => {
                    dump::restore(profile, &secrets, options, &mut tell).await
                }
            }
        };
        let given = |asked: &Asked<'_>| typed.remove(&asked.kind);
        let run = source.store.with_secrets(&saved, given, ran).await;
        match run {
            Err(CoreError::ToolFailed(run)) => Ok(*run),
            run => run,
        }
    }
}
