//! One cell as a file: the bytes of a binary column, the text of any other.

use std::borrow::Cow;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use df_driver_api::Engine;
use df_sql::quote;

use super::bytes;
use crate::CoreError;
use crate::export::NewFile;
use crate::schema::dialect;

/// The largest file a cell is loaded from, in megabytes.
const MAX_MB: u64 = 16;

/// Whether the cells of `engine` can be loaded from files and saved to them.
pub fn supports(engine: Engine) -> bool {
    !matches!(engine, Engine::MongoDb | Engine::Redis)
}

/// What the file `path` has for a cell of a column of type `type_name`, as the cell would
/// show it. Blocks while it reads.
pub fn load(path: &Path, engine: Engine, type_name: &str) -> Result<String, CoreError> {
    let dialect = dialect::of(engine)?;
    let limit = MAX_MB << 20;
    let mut content = Vec::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut content)?;
    if content.len() as u64 > limit {
        return Err(CoreError::FileTooLarge(MAX_MB));
    }
    if bytes::is_binary(engine, type_name) {
        return Ok(quote::binary(dialect, &content));
    }
    String::from_utf8(content).map_err(|_| CoreError::FileNotText)
}

/// Writes the value a cell shows, `value`, to the file `path`, which is replaced only by a
/// whole one. Blocks while it writes.
pub fn save(path: &Path, engine: Engine, type_name: &str, value: &str) -> Result<(), CoreError> {
    let content = match bytes::of_cell(engine, type_name, value) {
        Some(bytes) => Cow::Owned(bytes),
        // A blob column of SQLite holds texts and numbers too.
        None if engine != Engine::Sqlite && bytes::is_binary(engine, type_name) => {
            return Err(CoreError::CellNotHex);
        }
        None => Cow::Borrowed(value.as_bytes()),
    };
    Ok(NewFile::write(path, &content)?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A folder of this process for `test`.
    fn folder(test: &str) -> std::path::PathBuf {
        let name = format!("df-core-cell-file-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_file_loaded_and_saved_has_the_same_bytes() {
        let folder = folder("same");
        let (from, to) = (folder.join("from"), folder.join("to"));
        for (engine, type_name, content, shown) in [
            (Engine::Postgres, "bytea", &b"\0\xff"[..], "\\x00ff"),
            (Engine::MySql, "longblob", b"\0\xff", "0x00FF"),
            (Engine::MariaDb, "binary(2)", b"\0\xff", "0x00FF"),
            (Engine::SqlServer, "varbinary", b"\0\xff", "0x00FF"),
            (Engine::Sqlite, "BLOB", b"\0\xff", "X'00FF'"),
            (Engine::Postgres, "bytea", b"", "\\x"),
            (Engine::Postgres, "text", b"\\x41\r\n\n", "\\x41\r\n\n"),
            (Engine::MySql, "text", b"0x41", "0x41"),
        ] {
            fs::write(&from, content).unwrap();
            let value = load(&from, engine, type_name).unwrap();
            assert_eq!(value, shown, "{engine}");
            save(&to, engine, type_name, &value).unwrap();
            assert_eq!(fs::read(&to).unwrap(), content, "{engine}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_text_column_takes_only_utf_8() {
        let folder = folder("text");
        let file = folder.join("latin1");
        fs::write(&file, b"a\xf1o").unwrap();
        let loaded = load(&file, Engine::Postgres, "text");
        assert!(matches!(loaded, Err(CoreError::FileNotText)));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_over_the_limit_is_refused() {
        let folder = folder("limit");
        let file = folder.join("zeros");
        let zeros = File::create(&file).unwrap();
        zeros.set_len(MAX_MB << 20).unwrap();
        assert!(load(&file, Engine::Postgres, "text").is_ok());
        zeros.set_len((MAX_MB << 20) + 1).unwrap();
        let loaded = load(&file, Engine::Postgres, "text");
        assert!(matches!(loaded, Err(CoreError::FileTooLarge(MAX_MB))));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn bytes_that_are_not_in_hex_leave_the_file_as_it_was() {
        let folder = folder("escape");
        let file = folder.join("old");
        fs::write(&file, "old").unwrap();
        let saved = save(&file, Engine::Postgres, "bytea", "\\000a");
        assert!(matches!(saved, Err(CoreError::CellNotHex)));
        assert_eq!(fs::read(&file).unwrap(), b"old");
        // SQLite types each value by itself.
        save(&file, Engine::Sqlite, "blob", "text").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"text");
        fs::remove_dir_all(folder).unwrap();
    }
}
