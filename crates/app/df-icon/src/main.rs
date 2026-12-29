//! Writes this system's package icons to the folder given, before `cargo packager` reads
//! them.

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .ok_or("usage: df-icon <folder>")?;
    df_icon::write_package_icons(Path::new(&directory), std::env::consts::OS)?;
    Ok(())
}
