//! Reaching `dataforge-mcp` and `dataforge-cli` inside an AppImage. The image starts only the
//! app, and is mounted on a folder that goes when the app does, so the app hands over to them.

use std::env;
#[cfg(unix)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Asks the app to run as the MCP server.
pub const SERVER_ARGUMENT: &str = "--mcp";
/// Asks the app to run as the command line, with the arguments that follow.
#[cfg(unix)]
const CLI_ARGUMENT: &str = "--cli";
#[cfg(unix)]
const CLI_PROGRAM: &str = "dataforge-cli";

/// The file of the AppImage `app` runs from, if it runs from one.
pub fn image_of(app: &Path) -> Option<PathBuf> {
    // What an AppImage starts inherits these too, so they may be of another program.
    let mounted = env::var_os("APPDIR").filter(|folder| !folder.is_empty())?;
    app.starts_with(mounted)
        .then(|| env::var_os("APPIMAGE").map(PathBuf::from))?
}

/// The program packed beside the app that `arguments` ask for, and what it is given.
#[cfg(unix)]
pub fn handover(
    mut arguments: impl Iterator<Item = OsString>,
) -> Option<(&'static str, Vec<OsString>)> {
    let first = arguments.next()?;
    if first == SERVER_ARGUMENT {
        Some(("dataforge-mcp", Vec::new()))
    } else if first == CLI_ARGUMENT {
        Some((CLI_PROGRAM, arguments.collect()))
    } else {
        None
    }
}

/// Becomes `program`, packed beside the app; returns only if it cannot.
#[cfg(unix)]
pub fn become_sibling(program: &str, arguments: Vec<OsString>) -> std::io::Error {
    use std::os::unix::process::CommandExt;

    let app = match env::current_exe() {
        Ok(app) => app,
        Err(error) => return error,
    };
    let mut command = std::process::Command::new(app.with_file_name(program));
    // An AppImage starts the app from inside itself, and says in OWD where it was run from:
    // the paths given to the command line are relative to that folder.
    if program == CLI_PROGRAM
        && image_of(&app).is_some()
        && let Some(folder) = env::var_os("OWD")
    {
        command.current_dir(folder);
    }
    command.args(arguments).exec()
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::ffi::OsStringExt;

    use super::*;

    fn asked(arguments: &[OsString]) -> Option<(&'static str, Vec<OsString>)> {
        handover(arguments.iter().cloned())
    }

    #[test]
    fn the_first_argument_chooses_the_program_and_its_arguments() {
        let not_utf8 = OsString::from_vec(vec![b'a', 0xff]);
        let rest = ["query".into(), "--cli".into(), not_utf8];
        let cli = [&["--cli".into()], &rest[..]].concat();
        assert_eq!(asked(&cli), Some(("dataforge-cli", rest.to_vec())));
        assert_eq!(
            asked(&["--mcp".into(), "more".into()]),
            Some(("dataforge-mcp", Vec::new()))
        );
        assert_eq!(asked(&["file.sql".into(), "--cli".into()]), None);
        assert_eq!(asked(&[]), None);
    }
}
