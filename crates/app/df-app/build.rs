//! Prepares the icon the binary carries: for the window on Linux, for the file on Windows.

use std::path::PathBuf;
use std::{env, fs};

/// What window managers show at most, in a task switcher.
const WINDOW_ICON_SIZE: u32 = 128;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let source = df_icon::source()?;
    match env::var("CARGO_CFG_TARGET_OS")?.as_str() {
        "linux" => {
            let icon = df_icon::scaled(&source, WINDOW_ICON_SIZE);
            fs::write(out.join("window_icon.rgba"), icon.as_raw())?;
        }
        "windows" => {
            df_icon::write_ico(&source, &out.join("dataforge.ico"))?;
            // GPUI gives its windows the icon numbered 1.
            let resources = out.join("icon.rc");
            fs::write(&resources, "1 ICON \"dataforge.ico\"\n")?;
            embed_resource::compile(&resources, embed_resource::ParamsIncludeDirs([&out]))
                .manifest_required()?;
        }
        _ => {}
    }
    Ok(())
}
