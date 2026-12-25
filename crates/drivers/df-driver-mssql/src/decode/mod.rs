//! Reads the first result of a response as display text.

mod temporal;
mod types;
mod value;

use df_driver_api::{Column, DriverError, Row};
use futures_util::TryStreamExt;
use tiberius::{ColumnType, QueryItem, QueryStream};

use crate::error;
use crate::link::Link;

/// The first result set of a running request.
pub(crate) struct Results<'a> {
    stream: QueryStream<'a>,
    link: &'a Link,
    /// Empty when the request returns no rows.
    pub(crate) columns: Vec<Column>,
    /// The first row, which was read to name the column types.
    first: Option<Row>,
    ended: bool,
}

impl<'a> Results<'a> {
    pub(crate) async fn open(stream: QueryStream<'a>, link: &'a Link) -> Result<Self, DriverError> {
        let mut results = Self {
            stream,
            link,
            columns: Vec::new(),
            first: None,
            ended: false,
        };
        let Some(QueryItem::Metadata(metadata)) = results.next_item().await? else {
            results.ended = true;
            return Ok(results);
        };
        let described: Vec<(String, ColumnType)> = metadata
            .columns()
            .iter()
            .map(|c| (c.name().to_owned(), c.column_type()))
            .collect();
        let first = results.next_tiberius_row().await?;
        results.columns = described
            .into_iter()
            .enumerate()
            .map(|(index, (name, column_type))| {
                let value = first
                    .as_ref()
                    .and_then(|row| row.cells().nth(index))
                    .map(|(_, data)| data);
                Column {
                    name,
                    type_name: types::type_name(column_type, value).to_owned(),
                }
            })
            .collect();
        results.first = first.as_ref().map(value::row);
        Ok(results)
    }

    /// The next row of the first result. At its end, whatever follows is read away,
    /// which is also where a later statement's error arrives.
    pub(crate) async fn next_row(&mut self) -> Result<Option<Row>, DriverError> {
        if let Some(row) = self.first.take() {
            return Ok(Some(row));
        }
        Ok(self.next_tiberius_row().await?.as_ref().map(value::row))
    }

    async fn next_tiberius_row(&mut self) -> Result<Option<tiberius::Row>, DriverError> {
        if self.ended {
            return Ok(None);
        }
        if let Some(QueryItem::Row(row)) = self.next_item().await? {
            return Ok(Some(row));
        }
        while self.next_item().await?.is_some() {}
        self.ended = true;
        Ok(None)
    }

    async fn next_item(&mut self) -> Result<Option<QueryItem>, DriverError> {
        // Between two items is where a cancelled response can be left.
        if self.link.cancel_requested() {
            return Err(error::cancelled());
        }
        self.stream.try_next().await.map_err(error::from_tiberius)
    }
}
