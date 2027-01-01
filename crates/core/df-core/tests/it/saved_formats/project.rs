//! What the fixture's project was saved with.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use df_core::ObjectKind;
use df_core::workspace::{
    Bookmark, BookmarkedObject, Caret, ExplorerLayout, ExportChoice, FieldChoice, HistoryEntry,
    HistoryOutcome, LocalHistory, OpenTab, QueryFile, QueryHistory, Revision, SavedColumn,
    SavedDock, SavedLayout, SavedTab, TableKey,
};
use df_sql::Dialect;

/// A name the file and folder names have to escape.
pub(super) const PROJECT: &str = "Demo Shop";
pub(super) const CONSOLE: &str = "shop-postgres";

/// The query files by data source: name, text and chosen dialect.
pub(super) const QUERIES: [(&str, &str, &str, Option<Dialect>); 2] = [
    (
        "shop-mysql",
        "query_1.sql",
        "select `id` from `orders`;\n",
        None,
    ),
    (
        "shop-postgres",
        "top customers.sql",
        "-- best first\nselect * from sales.customers\norder by total desc;\n",
        Some(Dialect::Postgres),
    ),
];

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::new(1_790_000_000 + seconds, 250_000_000)
}

fn tab(data_source: &str, text: &str, line: usize, column: usize) -> SavedTab {
    SavedTab {
        data_source: data_source.into(),
        text: text.into(),
        caret: Caret { line, column },
    }
}

/// `file` is the query file of `shop-postgres`, which the first tab edits.
pub(super) fn tabs(file: QueryFile) -> Vec<OpenTab> {
    vec![
        OpenTab {
            tab: tab("shop-postgres", QUERIES[1].2, 3, 9),
            title: None,
            file: Some(file),
            dialect: None,
        },
        tab("shop-mysql", "select 1;\nselect 'ñandú';", 2, 8).into(),
        OpenTab {
            tab: tab("removed-source", "exec sp_who;", 1, 1),
            title: None,
            file: None,
            dialect: Some(Dialect::SqlServer),
        },
    ]
}

fn dock(size: f32, open: bool) -> SavedDock {
    SavedDock { size, open }
}

pub(super) fn docks() -> SavedLayout {
    SavedLayout {
        left: dock(320.5, true),
        bottom: dock(240., false),
        right: Some(dock(410., true)),
    }
}

/// The named layouts, in the order saved; the last one is current.
pub(super) fn layouts() -> [(&'static str, SavedLayout); 2] {
    let narrow = SavedLayout {
        left: dock(180., false),
        bottom: dock(520., true),
        right: None,
    };
    [("Wide", docks()), ("Focus", narrow)]
}

pub(super) fn history() -> QueryHistory {
    let mut history = QueryHistory::default();
    history.push(HistoryEntry {
        sql: "select * from sales.orders".into(),
        started_at: at(0),
        duration: Duration::from_micros(1_234_567),
        data_source: "shop-postgres".into(),
        outcome: HistoryOutcome::Succeeded {
            rows: 200,
            has_more: true,
        },
    });
    history.push(HistoryEntry {
        sql: "delete from missing".into(),
        started_at: at(60),
        duration: Duration::from_millis(3),
        data_source: "shop-mysql".into(),
        outcome: HistoryOutcome::Failed,
    });
    history
}

pub(super) fn local_history() -> LocalHistory {
    let mut history = LocalHistory::default();
    history.record(Revision {
        text: "select 1;".into(),
        recorded_at: at(10),
        label: None,
    });
    history.record(Revision {
        text: "select 1;\nselect 2;".into(),
        recorded_at: at(20),
        label: Some("before the release".into()),
    });
    history
}

fn column(name: &str, hidden: bool, pinned: bool, width: Option<f32>) -> SavedColumn {
    SavedColumn {
        name: name.into(),
        hidden,
        pinned,
        width,
    }
}

/// The tables whose grid columns were laid out.
pub(super) fn columns() -> [(TableKey, Vec<SavedColumn>); 2] {
    let table = |data_source: &str, schema: &str, table: &str| TableKey {
        data_source: data_source.into(),
        schema: schema.into(),
        table: table.into(),
    };
    [
        (
            table("shop-postgres", "sales", "orders"),
            vec![
                column("total", false, true, Some(140.5)),
                column("id", false, false, None),
                column("notes", true, false, Some(300.)),
            ],
        ),
        (
            table("shop-mysql", "shop", "customers"),
            vec![column("name", false, false, Some(220.))],
        ),
    ]
}

/// The hidden schemas, by data source.
pub(super) fn hidden_schemas() -> [(&'static str, BTreeSet<String>); 2] {
    let set = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    [
        ("shop-postgres", set(&["audit", "staging"])),
        ("shop-mssql", set(&["guest"])),
    ]
}

/// Folders, the sources in them and the bookmarks.
pub(super) fn explorer() -> ExplorerLayout {
    let mut layout = ExplorerLayout::default();
    layout.create_folder("Empty").expect("a folder");
    layout
        .place("shop-postgres", Some("Work/Reports"))
        .expect("a folder");
    layout.place("shop-mysql", Some("Work")).expect("a folder");
    layout.toggle_bookmark(Bookmark {
        data_source: "shop-mongo".into(),
        object: None,
    });
    let partition = ObjectKind::Partition {
        parent: "orders".into(),
    };
    for (kind, name) in [
        (ObjectKind::Schema, "sales"),
        (ObjectKind::Table, "orders"),
        (partition, "orders_2026"),
        (ObjectKind::View, "open_orders"),
        (ObjectKind::MaterializedView, "totals"),
        (ObjectKind::Routine, "close_day"),
    ] {
        layout.toggle_bookmark(Bookmark {
            data_source: "shop-postgres".into(),
            object: Some(BookmarkedObject {
                schema: "sales".into(),
                kind,
                name: name.into(),
            }),
        });
    }
    layout
}

/// How rows were last exported, which `v0.1.1` started to save.
pub(super) fn export(version: &str) -> Option<ExportChoice> {
    (version != "v0.1.0").then(|| ExportChoice {
        format: "Hash-separated".into(),
        fields: Some(FieldChoice {
            header: false,
            null_text: "\\N".into(),
        }),
    })
}
