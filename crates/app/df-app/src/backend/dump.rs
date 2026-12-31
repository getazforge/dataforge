//! Dumping a source with its engine's own tool. Whoever drops the answer ends the tool.

use std::future::Future;

use df_core::CoreError;
use df_core::dump::{self, DumpOptions, ToolRun};
use tokio::sync::mpsc;

use super::command::Reply;
use super::{Backend, BrowseCommand, Core, worker::answer};

#[derive(Debug)]
pub struct DumpRequest {
    pub options: DumpOptions,
    /// Takes each line the tool writes.
    pub messages: mpsc::UnboundedSender<String>,
}

impl Backend {
    /// Answers with the run of the tool, also when the tool failed.
    pub fn dump(
        &self,
        request: DumpRequest,
    ) -> impl Future<Output = Result<ToolRun, String>> + use<> {
        self.browse(move |reply| BrowseCommand::Dump(request, reply))
    }

    /// The command line of a dump, or why it is refused.
    pub fn dump_command(
        &self,
        options: DumpOptions,
    ) -> impl Future<Output = Result<String, String>> + use<> {
        self.browse(move |reply| BrowseCommand::DumpCommand(options, reply))
    }
}

impl Core {
    pub(super) fn dump_command(&self, options: &DumpOptions) -> Result<String, CoreError> {
        dump::command_line(&self.source().saved.profile, options)
    }

    pub(super) async fn dump(&self, request: DumpRequest, mut reply: Reply<ToolRun>) {
        // Boxed, as a session's opening is.
        let run = Box::pin(self.run_dump(request));
        tokio::select! {
            run = run => answer(reply, run),
            () = reply.closed() => {}
        }
    }

    async fn run_dump(&self, request: DumpRequest) -> Result<ToolRun, CoreError> {
        let DumpRequest { options, messages } = request;
        let source = self.source();
        let saved = source.current();
        let typed = self.typed_password(&source, &saved).await?;
        let dumped = async |secrets| {
            let mut tell = |line: &str| {
                // Nobody reads them once the window closes.
                let _ = messages.send(line.to_owned());
            };
            dump::dump(&saved.profile, &secrets, &options, &mut tell).await
        };
        let run = source.store.with_password(&saved, |_| typed, dumped).await;
        match run {
            Err(CoreError::ToolFailed(run)) => Ok(*run),
            run => run,
        }
    }
}
