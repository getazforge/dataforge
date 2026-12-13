//! The benchmarks' grid: every cell is computed from its coordinates, standing in for
//! a bounded window filled from the server.

use gpui_kit::component::table::Column;
use gpui_kit::*;

pub const ROWS: usize = 10_000_000;
const EXTRA_COLUMNS: usize = 196;
const STATUSES: [&str; 4] = ["new", "paid", "shipped", "cancelled"];

pub fn columns() -> Vec<Column> {
    let mut columns = vec![
        Column::new("id", "id").width(px(90.)).text_right(),
        Column::new("customer", "customer").width(px(140.)),
        Column::new("amount", "amount").width(px(100.)).text_right(),
        Column::new("status", "status").width(px(90.)),
    ];
    columns.extend(
        (0..EXTRA_COLUMNS)
            .map(|ix| Column::new(format!("c{ix}"), format!("col_{ix}")).width(px(110.))),
    );
    columns
}

pub fn cell(row: usize, col: usize) -> SharedString {
    let mix = (row as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    match col {
        0 => (row + 1).to_string(),
        1 => format!("customer_{:05}", mix % 50_000),
        2 => format!("{}.{:02}", mix % 10_000, mix % 100),
        3 => STATUSES[(mix % 4) as usize].to_string(),
        _ => format!("v{}_{}", col, mix % 1_000_000),
    }
    .into()
}
