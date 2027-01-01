//! `dataforge-cli`: lists, adds and tests the saved data sources from a terminal.

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use df_core::config_dir;
use df_core::connection::{KEYCHAIN_SERVICE, ProfileStore};
use forge_secrets::{KeychainStore, Secret};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let config_dir = config_dir::from_env().map_err(anyhow::Error::msg)?;
    let keychain = Arc::new(KeychainStore::new(KEYCHAIN_SERVICE));
    let store = ProfileStore::in_config_dir(&config_dir, keychain);
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| {
            let text = argument.into_string();
            text.map_err(|_| anyhow::anyhow!("an argument is not valid Unicode"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let answer = df_cli::run(arguments, &store, prompt).await?;
    // Not `println!`, which panics when the reader of a pipe has gone.
    Ok(writeln!(std::io::stdout(), "{answer}")?)
}

/// Asks on the terminal itself, so a redirected output holds the answer alone.
fn prompt(source: &str) -> std::io::Result<Secret> {
    rpassword::prompt_password(format!("Password of {source}: ")).map(Secret::new)
}
