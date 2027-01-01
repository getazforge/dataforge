//! `dataforge-cli`: lists, adds and tests the saved data sources from a terminal, and runs
//! queries and exports on them.

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;

use df_cli::Console;
use df_core::config_dir;
use df_core::connection::{Asked, KEYCHAIN_SERVICE, ProfileStore};
use forge_secrets::{KeychainStore, Secret};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let config_dir = config_dir::from_env().map_err(|error| format!("error: {error}"))?;
    let keychain = Arc::new(KeychainStore::new(KEYCHAIN_SERVICE));
    let store = ProfileStore::in_config_dir(&config_dir, keychain);
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| argument.into_string())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "error: an argument is not valid Unicode".to_owned())?;
    let console = Console {
        input: &mut io::stdin(),
        output: &mut tokio::io::stdout(),
        remarks: &mut io::stderr(),
        password: &mut password,
        type_name: &mut type_name,
    };
    df_cli::run(arguments, &store, console).await
}

/// Asks on the terminal itself, so a redirected output holds the answer alone.
fn password(asked: &Asked<'_>) -> io::Result<Secret> {
    let Asked { kind, connection } = asked;
    rpassword::prompt_password(format!("{} of {connection}: ", kind.title())).map(Secret::new)
}

fn type_name(source: &str) -> io::Result<String> {
    if !io::stdin().is_terminal() {
        return Err(io::Error::other("standard input is not a terminal"));
    }
    write!(io::stderr(), "Write to {source} (production)? Name: ")?;
    let mut typed = String::new();
    io::stdin().read_line(&mut typed)?;
    Ok(typed)
}
