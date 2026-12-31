//! A value the grid holds already, read in the same parts as one on the server.

use std::ops::Range;

use df_driver_api::Engine;

use super::{CHUNK_SIZE, Content, Part};
use crate::grid::bytes;

#[derive(Debug)]
pub struct HeldValue {
    text: String,
    /// Where `text` has the hex digits of a binary value.
    digits: Option<Range<usize>>,
    /// In the unit of [`Part::size`].
    size: u64,
    /// How much of `text`, or of its digits, was read.
    read: usize,
}

impl HeldValue {
    /// `text` as a cell of a column of the type `type_name` has it.
    pub fn new(engine: Engine, type_name: &str, text: String) -> Self {
        let digits = digits(engine, type_name, &text);
        let size = match &digits {
            Some(digits) => digits.len() / 2,
            None => text.chars().count(),
        };
        Self {
            size: size as u64,
            text,
            digits,
            read: 0,
        }
    }

    /// Whether it takes more than one part.
    pub fn is_long(&self) -> bool {
        self.size > CHUNK_SIZE
    }

    /// The part after those read; empty at the end.
    pub fn next_part(&mut self) -> Part {
        let (content, more) = match &self.digits {
            Some(digits) => {
                let digits = &self.text[digits.clone()];
                let end = digits.len().min(self.read + 2 * CHUNK_SIZE as usize);
                let part = bytes::decode_hex(&digits[self.read..end]).unwrap_or_default();
                self.read = end;
                (Content::Binary(part), end < digits.len())
            }
            None => {
                let rest = &self.text[self.read..];
                let end = rest.char_indices().nth(CHUNK_SIZE as usize);
                let part = &rest[..end.map_or(rest.len(), |(end, _)| end)];
                self.read += part.len();
                (Content::Text(part.to_owned()), end.is_some())
            }
        };
        Part {
            content,
            size: self.size,
            more,
        }
    }
}

/// Where `text` spells bytes, if it does, as the driver of the engine writes them.
fn digits(engine: Engine, type_name: &str, text: &str) -> Option<Range<usize>> {
    let (start, end) = match engine {
        Engine::Postgres if type_name == "bytea" => ("\\x", ""),
        // Its values are typed one by one, and a blob is shown as its literal.
        Engine::Sqlite => ("X'", "'"),
        _ if bytes::is_bytes(engine, type_name) => ("0x", ""),
        _ => return None,
    };
    let digits = text.strip_prefix(start)?.strip_suffix(end)?;
    let spells = digits.len().is_multiple_of(2) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    spells.then(|| start.len()..start.len() + digits.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_read_in_characters() {
        let text = "aé€😀".repeat(20_000);
        let mut held = HeldValue::new(Engine::Postgres, "text", text.clone());
        assert!(held.is_long());
        let (first, second) = (held.next_part(), held.next_part());
        assert_eq!((first.size, first.more), (80_000, true));
        assert_eq!((second.size, second.more), (80_000, false));
        let (Content::Text(first), Content::Text(second)) = (first.content, second.content) else {
            panic!("expected text");
        };
        assert_eq!(first.chars().count() as u64, CHUNK_SIZE);
        assert_eq!(first + &second, text);
    }

    #[test]
    fn bytes_are_read_as_each_engine_shows_them() {
        for (engine, type_name, text) in [
            (Engine::Postgres, "bytea", "\\x00ff41"),
            (Engine::MySql, "longblob", "0x00FF41"),
            (Engine::SqlServer, "varbinary", "0x00FF41"),
            (Engine::Sqlite, "blob", "X'00FF41'"),
        ] {
            let part = HeldValue::new(engine, type_name, text.to_owned()).next_part();
            let expected = Part {
                content: Content::Binary(vec![0x00, 0xFF, 0x41]),
                size: 3,
                more: false,
            };
            assert_eq!(part, expected, "{engine:?}");
        }
    }

    #[test]
    fn what_does_not_spell_bytes_is_text() {
        for (engine, type_name, text) in [
            (Engine::Postgres, "text", "\\x00"),
            (Engine::Postgres, "bytea", "\\000abc"),
            (Engine::MySql, "varchar", "0x00"),
            (Engine::Sqlite, "text", "X'0'"),
            (Engine::MongoDb, "binData", "0x00"),
        ] {
            let part = HeldValue::new(engine, type_name, text.to_owned()).next_part();
            assert_eq!(part.content, Content::Text(text.to_owned()));
        }
    }

    #[test]
    fn long_bytes_end_each_part_at_a_whole_line_of_hex() {
        let text = format!("\\x{}", "ab".repeat(CHUNK_SIZE as usize + 1));
        let mut held = HeldValue::new(Engine::Postgres, "bytea", text);
        let sizes = [held.next_part(), held.next_part()].map(|part| match part.content {
            Content::Binary(bytes) => bytes.len(),
            _ => panic!("expected bytes"),
        });
        assert_eq!(sizes, [CHUNK_SIZE as usize, 1]);
    }
}
