//! A JSON array of objects, parsed as its records are taken. The file is read twice:
//! first to check it, then for the records.

use std::fmt;
use std::io::{Read, Seek};
use std::path::Path;

use serde::de::{Deserializer as _, SeqAccess, Visitor};
use serde_json::{Map, Value};
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

use super::Record;
use crate::CoreError;

/// Records handed over at once: one by one, waking the other thread costs more than parsing.
const CHUNK: usize = 64;

/// The records of a file, as a blocking task parses them.
#[derive(Debug)]
pub(in crate::import) struct Records {
    chunks: mpsc::Receiver<Result<Vec<Record>, CoreError>>,
    chunk: std::vec::IntoIter<Record>,
}

impl Records {
    pub async fn next(&mut self) -> Result<Option<Record>, CoreError> {
        loop {
            if let Some(record) = self.chunk.next() {
                return Ok(Some(record));
            }
            let Some(chunk) = self.chunks.recv().await else {
                return Ok(None);
            };
            self.chunk = chunk?.into_iter();
        }
    }
}

/// Checks the whole file, so that a malformed one is refused before any of it is used,
/// then parses it again as the records are asked for. Returns them and the column names:
/// the keys of the first object.
pub(super) async fn open(path: &Path) -> Result<(Records, Vec<String>), CoreError> {
    let path = path.to_owned();
    let checked = spawn_blocking(move || {
        let mut file = std::fs::File::open(path)?;
        let names = json_names(&file)?;
        file.rewind()?;
        Ok::<_, CoreError>((file, names))
    });
    let (file, names) = checked.await.map_err(std::io::Error::other)??;
    let (sender, chunks) = mpsc::channel(1);
    let columns = names.clone();
    spawn_blocking(move || {
        let mut line = 0;
        let mut chunk = Vec::new();
        let parsed = each_object(&file, |object| {
            line += 1;
            chunk.push(json_record(line, &columns, &object));
            chunk.len() < CHUNK || sender.blocking_send(Ok(std::mem::take(&mut chunk))).is_ok()
        });
        // Nobody is left to tell when the reader was dropped.
        let _ = sender.blocking_send(parsed.map(|()| chunk));
    });
    let records = Records {
        chunks,
        chunk: Vec::new().into_iter(),
    };
    Ok((records, names))
}

/// Reads the file to its end.
fn json_names(file: impl Read) -> Result<Vec<String>, CoreError> {
    let mut names = None;
    each_object(file, |object| {
        names.get_or_insert_with(|| object.keys().cloned().collect());
        true
    })?;
    Ok(names.unwrap_or_default())
}

/// Calls `take` with each object of the array in `file`, until it returns false.
fn each_object(
    file: impl Read,
    take: impl FnMut(Map<String, Value>) -> bool,
) -> Result<(), CoreError> {
    let mut json = serde_json::Deserializer::from_reader(std::io::BufReader::new(file));
    let read = json.deserialize_seq(Objects(take));
    read.and_then(|()| json.end()).map_err(|err| {
        if err.is_io() {
            std::io::Error::from(err).into()
        } else {
            CoreError::MalformedFile {
                line: err.line() as u64,
                reason: err.to_string(),
            }
        }
    })
}

/// Visits an array of objects without keeping them.
struct Objects<F>(F);

impl<'de, F: FnMut(Map<String, Value>) -> bool> Visitor<'de> for Objects<F> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a sequence")
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut array: A) -> Result<(), A::Error> {
        while let Some(object) = array.next_element()? {
            if !(self.0)(object) {
                break;
            }
        }
        Ok(())
    }
}

/// The values of `object` in the order of `names`. Numbers keep their digits; nested
/// arrays and objects become their JSON text.
fn json_record(line: u64, names: &[String], object: &Map<String, Value>) -> Record {
    Record {
        line,
        fields: names
            .iter()
            .map(|name| json_text(object.get(name)))
            .collect(),
    }
}

fn json_text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::super::Reader;
    use super::*;
    use crate::Format;

    fn owned(values: &[Option<&str>]) -> Vec<Option<String>> {
        values.iter().map(|v| v.map(str::to_owned)).collect()
    }

    fn json_records(bytes: &[u8]) -> Result<(Vec<String>, Vec<Record>), CoreError> {
        let names = json_names(bytes)?;
        let mut records = Vec::new();
        each_object(bytes, |object| {
            records.push(json_record(records.len() as u64 + 1, &names, &object));
            true
        })?;
        Ok((names, records))
    }

    /// Opens a file holding `text` as an import does.
    async fn open_text(text: &str) -> Result<(Reader, Option<Vec<String>>), CoreError> {
        static FILES: AtomicUsize = AtomicUsize::new(0);
        let number = FILES.fetch_add(1, Ordering::Relaxed);
        let name = format!("df-reader-{}-{number}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, text).unwrap();
        let opened = Reader::open(&path, &Format::Json, false).await;
        // The reader holds the file open.
        std::fs::remove_file(&path).unwrap();
        opened
    }

    async fn read_json(text: &str) -> (Vec<String>, Vec<Record>) {
        let (mut reader, names) = open_text(text).await.unwrap();
        let mut records = Vec::new();
        while let Some(record) = reader.next().await.unwrap() {
            records.push(record);
        }
        (names.unwrap(), records)
    }

    #[tokio::test]
    async fn json_objects_come_whole_and_in_order() {
        // Longer than the read buffer and than the objects parsed ahead.
        let long = "[{]},\"".repeat(5_000);
        let quoted = serde_json::to_string(&long).unwrap();
        let mut text = format!(r#"[{{"a": {quoted}, "b": {{"c": ["]", 1]}}}}"#);
        for id in 2..=200 {
            text.push_str(&format!(",\n{{\"b\": {id}}}"));
        }
        text.push(']');

        let (names, records) = read_json(&text).await;

        assert_eq!(names, ["a", "b"]);
        assert_eq!(
            records[0].fields,
            owned(&[Some(long.as_str()), Some(r#"{"c":["]",1]}"#)])
        );
        assert_eq!(records.len(), 200);
        assert_eq!(records[199].line, 200);
        assert_eq!(records[199].fields, owned(&[None, Some("200")]));
    }

    #[tokio::test]
    async fn an_empty_json_array_has_no_columns_and_no_records() {
        let (names, records) = read_json(" [ ]\n").await;
        assert!(names.is_empty());
        assert!(records.is_empty());
    }

    #[tokio::test]
    async fn a_malformed_json_file_is_refused_when_opened_with_the_line_in_the_file() {
        for (text, line) in [
            ("{\"a\": 1}", 1),
            ("\n\n3", 3),
            ("[{\"a\": 1},\n2]", 2),
            ("[{\"a\": 1},\n]", 2),
            ("[{\"a\": 1}]\n[]", 2),
            // Cut short after records that are fine.
            ("[{\"a\": 1},\n{\"a\": 2},\n{\"a\": \"x", 3),
            ("", 1),
        ] {
            let opened = open_text(text).await;
            assert!(
                matches!(&opened, Err(CoreError::MalformedFile { line: l, .. }) if *l == line),
                "{text:?}: {opened:?}"
            );
        }
    }

    #[test]
    fn json_keeps_key_order_digits_and_null() {
        let (names, records) =
            json_records(br#"[{"id": 1, "n": 12345678901234567890.5, "t": null, "b": true}]"#)
                .unwrap();
        assert_eq!(names, ["id", "n", "t", "b"]);
        assert_eq!(
            records[0].fields,
            owned(&[
                Some("1"),
                Some("12345678901234567890.5"),
                None,
                Some("true")
            ])
        );
    }
}
