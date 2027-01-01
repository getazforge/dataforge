//! Which tools an engine is dumped with, and where they are.

use std::path::{Path, PathBuf};

use df_driver_api::Engine;

use super::DumpFormat;

/// The names of the tools that dump an `engine`, the best first; none when DataForge
/// cannot dump it.
pub fn dump_tools(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Postgres => &["pg_dump"],
        Engine::MySql => &["mysqldump"],
        Engine::MariaDb => &["mariadb-dump", "mysqldump"],
        Engine::Sqlite | Engine::SqlServer | Engine::MongoDb | Engine::Redis => &[],
    }
}

/// The names of the tools that restore a dump of `format` into an `engine`, the best first;
/// none where [`dump_tools`] has none.
pub fn restore_tools(engine: Engine, format: DumpFormat) -> &'static [&'static str] {
    match (engine, format) {
        (Engine::Postgres, DumpFormat::Plain) => &["psql"],
        (Engine::Postgres, DumpFormat::Custom) => &["pg_restore"],
        (Engine::MySql, _) => &["mysql"],
        (Engine::MariaDb, _) => &["mariadb", "mysql"],
        (Engine::Sqlite | Engine::SqlServer | Engine::MongoDb | Engine::Redis, _) => &[],
    }
}

/// The program `tool` stands for: a path, or a bare name to look up on `PATH`. `None`
/// when there is nothing to run there.
pub fn find_tool(tool: &Path) -> Option<PathBuf> {
    let is_bare = tool.components().count() == 1 && !tool.is_absolute();
    if !is_bare {
        return runnable(tool.to_owned());
    }
    let folders = std::env::var_os("PATH")?;
    std::env::split_paths(&folders).find_map(|folder| runnable(folder.join(tool)))
}

#[cfg(unix)]
fn runnable(path: PathBuf) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let found = std::fs::metadata(&path).ok()?;
    (found.is_file() && found.permissions().mode() & 0o111 != 0).then_some(path)
}

/// Windows leaves the extension out of a program's name.
#[cfg(not(unix))]
fn runnable(path: PathBuf) -> Option<PathBuf> {
    let mut named = path.clone().into_os_string();
    named.push(std::env::consts::EXE_SUFFIX);
    [path, named.into()].into_iter().find(|path| path.is_file())
}

/// Whether `tool` is MariaDB's, which takes options of its own. Many systems install it
/// under MySQL's names, as links to it.
pub(super) fn is_mariadb(tool: &Path) -> bool {
    let program = find_tool(tool).and_then(|program| program.canonicalize().ok());
    let program = program.as_deref().unwrap_or(tool);
    let name = program.file_name().unwrap_or_default();
    name.to_string_lossy().starts_with("mariadb")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_is_found_by_its_path_and_a_missing_one_is_not() {
        let cargo = Path::new(env!("CARGO"));
        assert_eq!(find_tool(cargo).as_deref(), Some(cargo));
        assert!(find_tool(Path::new("cargo")).is_some_and(|found| found.is_absolute()));
        for missing in ["no-such-tool", "", "/no/such/tool"] {
            assert_eq!(find_tool(Path::new(missing)), None, "{missing}");
        }
        let folder = std::env::temp_dir();
        assert_eq!(find_tool(&folder), None, "a folder cannot be run");
    }

    #[test]
    fn a_tool_of_mariadb_is_told_by_its_name() {
        assert!(is_mariadb(Path::new("/no/such/mariadb-dump")));
        assert!(!is_mariadb(Path::new("/no/such/mysqldump")));
    }
}
