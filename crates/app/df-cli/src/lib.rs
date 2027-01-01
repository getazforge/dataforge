//! The commands of `dataforge-cli`. What a data source is, how it is saved and how a
//! statement runs on it are the core's; here are only the arguments and the answers.

mod arguments;
mod console;
mod export;
mod failure;
mod query;
mod results;
mod sources;
mod table;

use df_core::connection::ProfileStore;
use tokio::io::AsyncWriteExt;

use arguments::{Arguments, Command, USAGE};
pub use console::Console;
use failure::Failure;

/// Runs the command that `arguments` ask for. An error is the text for standard error.
pub async fn run(
    arguments: Vec<String>,
    store: &ProfileStore,
    console: Console<'_>,
) -> Result<(), String> {
    let as_text = |error: anyhow::Error| Failure::from(error).text(false);
    let Arguments { command, json } = arguments::parse(arguments).map_err(as_text)?;
    let answer = match command {
        Command::Help => Ok(USAGE.to_owned()),
        Command::List => sources::list(store, json),
        Command::Add(new) => sources::add(store, new, console.password, json),
        Command::Test { name } => sources::test(store, &name, console.password, json).await,
        Command::Export(export) => {
            let ran = export::run(store, export, json, console.password, console.remarks).await;
            Ok(ran.map_err(|failure| failure.text(json))?)
        }
        Command::Query(query) => {
            let ran = query::run(store, query, console).await;
            return ran.map_err(|failure| failure.text(json));
        }
    };
    let mut answer = answer.map_err(as_text)?;
    answer.push('\n');
    let printed = async {
        console.output.write_all(answer.as_bytes()).await?;
        console.output.flush().await
    };
    printed.await.map_err(|error| as_text(error.into()))
}
