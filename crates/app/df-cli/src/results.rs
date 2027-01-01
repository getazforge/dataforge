//! Prints the results of a query one after the other, each page as it is read.

use std::io;

use df_core::export::{ExportOptions, to_writer};
use df_core::{CoreError, Format};
use df_driver_api::{Row, RowStream};
use serde_json::json;
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::table::{line, widths};

/// Rows read and printed per step. The first ones also decide the widths of a table.
const PAGE_ROWS: usize = 1_000;
/// No column of a table is padded further than this.
const MAX_WIDTH: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Table,
    Csv,
    Json,
}

pub struct Results<'a> {
    style: Style,
    out: &'a mut (dyn AsyncWrite + Send + Unpin),
    remarks: &'a mut dyn io::Write,
    /// Something was printed already.
    started: bool,
}

impl<'a> Results<'a> {
    pub fn new(
        style: Style,
        out: &'a mut (dyn AsyncWrite + Send + Unpin),
        remarks: &'a mut dyn io::Write,
    ) -> Self {
        Self {
            style,
            out,
            remarks,
            started: false,
        }
    }

    /// Prints `rows` to their end and returns how many they were.
    pub async fn rows(&mut self, rows: &mut dyn RowStream) -> Result<u64, CoreError> {
        let format = match self.style {
            Style::Table => {
                self.separate().await?;
                return self.table(rows).await;
            }
            Style::Csv => {
                self.separate().await?;
                Format::Csv
            }
            // One array follows another with nothing in between.
            Style::Json => Format::Json,
        };
        let header = true;
        to_writer(rows, self.out, ExportOptions { format, header }).await
    }

    /// Says how many rows a statement without a result changed. CSV has no place for it.
    pub async fn changed(&mut self, rows: u64) -> Result<(), CoreError> {
        let text = match rows {
            1 => "1 row affected".to_owned(),
            _ => format!("{rows} rows affected"),
        };
        match self.style {
            Style::Table => {
                self.separate().await?;
                self.print(&format!("{text}\n")).await?;
            }
            Style::Csv => self.remark(&text)?,
            Style::Json => {
                let changed = json!({ "rows_affected": rows });
                self.print(&format!("{changed}\n")).await?;
            }
        }
        Ok(())
    }

    pub fn remark(&mut self, text: &str) -> Result<(), CoreError> {
        Ok(writeln!(self.remarks, "{text}")?)
    }

    /// An empty line between two results.
    async fn separate(&mut self) -> io::Result<()> {
        if std::mem::replace(&mut self.started, true) {
            self.print("\n").await?;
        }
        Ok(())
    }

    async fn table(&mut self, rows: &mut dyn RowStream) -> Result<u64, CoreError> {
        let names = rows.columns().iter().map(|column| printable(&column.name));
        let names: Vec<String> = names.collect();
        let mut page = next_page(rows).await?;
        let header = std::iter::once(names.as_slice());
        let mut widths = widths(header.chain(page.iter().map(Vec::as_slice)));
        for width in &mut widths {
            *width = (*width).min(MAX_WIDTH);
        }
        let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width)).collect();
        let rule = line(&rule, &widths);
        self.print(&format!("{}\n{rule}\n", line(&names, &widths)))
            .await?;
        let mut total = 0;
        while !page.is_empty() {
            let lines = page.iter().map(|row| line(row, &widths) + "\n");
            self.print(&lines.collect::<String>()).await?;
            total += page.len() as u64;
            page = next_page(rows).await?;
        }
        let count = if total == 1 { "row" } else { "rows" };
        self.print(&format!("({total} {count})\n")).await?;
        Ok(total)
    }

    async fn print(&mut self, text: &str) -> io::Result<()> {
        self.out.write_all(text.as_bytes()).await?;
        self.out.flush().await
    }
}

async fn next_page(rows: &mut dyn RowStream) -> Result<Vec<Vec<String>>, CoreError> {
    let cells = |row: Row| {
        let cells = row.into_iter();
        cells
            .map(|value| value.map_or_else(|| "NULL".to_owned(), |text| printable(&text)))
            .collect()
    };
    let page = rows.next_batch(PAGE_ROWS).await?;
    Ok(page.into_iter().map(cells).collect())
}

/// `text` on one line, and without what a terminal would obey.
fn printable(text: &str) -> String {
    let mut printable = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            printable.extend(c.escape_default());
        } else {
            printable.push(c);
        }
    }
    printable
}
