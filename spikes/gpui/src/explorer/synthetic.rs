//! The benchmarks' tree: 10 schemas of 10 000 tables, all expanded.

use gpui_kit::component::tree::TreeItem;

const SCHEMAS: usize = 10;
const TABLES_PER_SCHEMA: usize = 10_000;

pub const NODES: usize = SCHEMAS * (TABLES_PER_SCHEMA + 1);

pub fn items() -> Vec<TreeItem> {
    (0..SCHEMAS)
        .map(|schema| {
            let tables = (0..TABLES_PER_SCHEMA).map(|table| {
                TreeItem::new(format!("s{schema}.t{table}"), format!("table_{table:05}"))
            });
            TreeItem::new(format!("s{schema}"), format!("schema_{schema:02}"))
                .expanded(true)
                .children(tables.collect::<Vec<_>>())
        })
        .collect()
}
