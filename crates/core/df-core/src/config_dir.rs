//! The user's DataForge configuration folder. Only the binaries resolve it; the rest of
//! the core is given the path.

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Clone, Copy)]
enum Platform {
    Linux,
    MacOs,
    Windows,
}

const PLATFORM: Platform = if cfg!(target_os = "windows") {
    Platform::Windows
} else if cfg!(target_os = "macos") {
    Platform::MacOs
} else {
    Platform::Linux
};

/// This user's folder, or why there is none.
pub fn from_env() -> Result<PathBuf, &'static str> {
    resolve(PLATFORM, |name| std::env::var_os(name))
}

/// The folder on `platform`, given what `var` says each environment variable holds.
/// An empty variable counts as unset.
fn resolve(
    platform: Platform,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, &'static str> {
    let folder = |name| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    match platform {
        // The XDG specification says to ignore a relative path.
        Platform::Linux => folder("XDG_CONFIG_HOME")
            .filter(|path| path.has_root())
            .or_else(|| folder("HOME").map(|home| home.join(".config")))
            .map(|base| base.join("dataforge"))
            .ok_or("neither XDG_CONFIG_HOME nor HOME is set"),
        Platform::MacOs => folder("HOME")
            .map(|home| home.join("Library/Application Support/DataForge"))
            .ok_or("HOME is not set"),
        Platform::Windows => folder("APPDATA")
            .map(|data| data.join("DataForge"))
            .ok_or("APPDATA is not set"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn resolved(platform: Platform, set: &[(&str, &str)]) -> Result<PathBuf, &'static str> {
        resolve(platform, |name| {
            let value = set.iter().find(|(set, _)| *set == name);
            value.map(|(_, value)| OsString::from(value))
        })
    }

    #[test]
    fn linux_prefers_xdg_config_home_and_falls_back_to_the_home_folder() {
        let fallback = Ok(Path::new("/fake-home/.config/dataforge").to_owned());
        let home = ("HOME", "/fake-home");

        assert_eq!(
            resolved(Platform::Linux, &[("XDG_CONFIG_HOME", "/xdg"), home]),
            Ok(Path::new("/xdg/dataforge").to_owned())
        );
        for ignored in ["", "relative"] {
            let set = [("XDG_CONFIG_HOME", ignored), home];
            assert_eq!(resolved(Platform::Linux, &set), fallback);
        }
        assert_eq!(resolved(Platform::Linux, &[home]), fallback);
        assert!(resolved(Platform::Linux, &[("HOME", "")]).is_err());
    }

    #[test]
    fn macos_uses_application_support() {
        assert_eq!(
            resolved(Platform::MacOs, &[("HOME", "/fake-home")]),
            Ok(Path::new("/fake-home/Library/Application Support/DataForge").to_owned())
        );
        assert!(resolved(Platform::MacOs, &[("XDG_CONFIG_HOME", "/xdg")]).is_err());
    }

    #[test]
    fn windows_uses_appdata() {
        assert_eq!(
            resolved(Platform::Windows, &[("APPDATA", "/roaming")]),
            Ok(Path::new("/roaming/DataForge").to_owned())
        );
        assert!(resolved(Platform::Windows, &[("HOME", "/fake-home")]).is_err());
    }
}
