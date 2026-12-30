//! Reaching `dataforge-mcp` inside an AppImage. The image starts only the app, and is
//! mounted on a folder that goes when the app does, so the app hands over to the server.

use std::env;
use std::path::{Path, PathBuf};

/// Asks the app to run as the MCP server.
pub const SERVER_ARGUMENT: &str = "--mcp";

/// The file of the AppImage `app` runs from, if it runs from one.
pub fn image_of(app: &Path) -> Option<PathBuf> {
    // What an AppImage starts inherits these too, so they may be of another program.
    let mounted = env::var_os("APPDIR").filter(|folder| !folder.is_empty())?;
    app.starts_with(mounted)
        .then(|| env::var_os("APPIMAGE").map(PathBuf::from))?
}

/// Becomes the server packed beside the app; returns only if it cannot.
#[cfg(unix)]
pub fn become_server() -> std::io::Error {
    use std::os::unix::process::CommandExt;

    match env::current_exe() {
        Ok(app) => std::process::Command::new(app.with_file_name("dataforge-mcp")).exec(),
        Err(error) => error,
    }
}
