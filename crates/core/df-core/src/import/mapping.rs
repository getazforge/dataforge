//! Which fields of a record are imported, and how many it must have.

use df_driver_api::{ColumnInfo, DriverError, ErrorKind};

use super::Rejection;
use super::reader::Record;

#[derive(Debug, Default)]
pub(super) struct Mapping {
    /// The fields of every record; unknown when nothing names them.
    width: Option<usize>,
    /// The positions of those imported; `None` for all.
    picked: Option<Vec<usize>>,
}

impl Mapping {
    /// Every field, one for each column of the file.
    pub fn all(width: Option<usize>) -> Self {
        Self {
            width,
            picked: None,
        }
    }

    /// The fields that `columns` gives a target.
    pub fn chosen(columns: &[Option<String>]) -> Self {
        let picked = columns.iter().enumerate();
        let picked = picked.filter_map(|(ix, target)| target.as_ref().map(|_| ix));
        Self {
            width: Some(columns.len()),
            picked: Some(picked.collect()),
        }
    }

    /// The fields of `record` to import. One with too few or too many is refused: there is
    /// no telling which column each value is for.
    pub fn place(&self, mut record: Record) -> Result<Record, Box<Rejection>> {
        let found = record.fields.len();
        if let Some(width) = self.width.filter(|&width| width != found) {
            let message = format!("the number of values is {found}, not {width}");
            return Err(Box::new(Rejection {
                line: record.line,
                column: None,
                value: None,
                error: DriverError::new(ErrorKind::Server, message),
            }));
        }
        if let Some(picked) = &self.picked {
            let fields = &mut record.fields;
            record.fields = picked.iter().map(|&ix| fields[ix].take()).collect();
        }
        Ok(record)
    }
}

/// The one of `columns` called `name`, or called so but for its case. Where names that
/// differ in case are two columns, the insert refuses the wrong one.
pub(super) fn column_named<'a>(columns: &'a [ColumnInfo], name: &str) -> Option<&'a ColumnInfo> {
    let exact = columns.iter().find(|c| c.name == name);
    exact.or_else(|| {
        let name = name.to_lowercase();
        columns.iter().find(|c| c.name.to_lowercase() == name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_chosen_fields_and_refuses_another_width() {
        let record = |fields: &[&str]| Record {
            line: 7,
            fields: fields.iter().map(|f| Some((*f).to_owned())).collect(),
        };
        let mapping = Mapping::chosen(&[Some("id".into()), None, Some("note".into())]);
        assert_eq!(
            mapping.place(record(&["1", "x", "a"])),
            Ok(record(&["1", "a"]))
        );
        let refused = mapping.place(record(&["1", "x"])).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "line 7, the number of values is 2, not 3"
        );
        assert!(Mapping::all(None).place(record(&["1"])).is_ok());
    }
}
