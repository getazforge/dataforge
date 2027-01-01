//! The commands of `dataforge-cli`. What a data source is and how it is saved is the
//! core's; here are only the arguments and the answers.

mod arguments;
mod sources;

use std::io;

use df_core::connection::ProfileStore;
use forge_secrets::Secret;

use arguments::{Arguments, Command, USAGE};

/// Runs the command that `arguments` ask for and returns its answer. `prompt` asks for
/// the password of the data source it is given the name of.
pub async fn run(
    arguments: Vec<String>,
    store: &ProfileStore,
    prompt: impl FnOnce(&str) -> io::Result<Secret>,
) -> anyhow::Result<String> {
    let Arguments { command, json } = arguments::parse(arguments)?;
    match command {
        Command::Help => Ok(USAGE.to_owned()),
        Command::List => sources::list(store, json),
        Command::Add(new) => sources::add(store, new, prompt, json),
        Command::Test { name } => sources::test(store, &name, prompt, json).await,
    }
}
