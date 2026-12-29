# DataForge

A native, cross-platform, open-source database IDE written in Rust. Part of the AZForge family, next to FileForge.

DataForge aims to cover the database workflows people use JetBrains DataGrip for — connect, browse, query, edit data, change schemas, import and export — in a single native binary that starts fast and stays small.

> **Status: research and design.** There is no usable build yet. The figures for DataForge below are design targets, not results. They will be replaced by benchmark numbers as the code lands.

## Why

We measured DataGrip 2026.3 on a workstation before writing any code. It is an excellent tool, and its SQL intelligence is the bar to reach. Its cost is the footprint: a JVM for the IDE plus one helper JVM per connected data source.

## DataGrip measured, DataForge targeted

| Metric | DataGrip 2026.3 (measured) | DataForge (target) |
|---|---|---|
| Warm start to main window | 2.1–3.7 s | under 300 ms |
| Idle memory, no connections | 1.8–2.0 GB | under 150 MB |
| Memory per extra SQL connection | 130–270 MB (a separate JVM each) | under 15 MB (in-process drivers) |
| Memory with 8 connections open | 6.1 GB across 11 processes | under 400 MB in one process |
| First 500 rows of a 5 M-row table, warm | 308–323 ms (server time 1–2 ms) | under 50 ms |
| First page of a 200-column table, warm | 350–438 ms | under 50 ms |
| One-row result (any engine) | about 300 ms minimum | one frame after the server answers |
| Large results | pages of 500 rows | continuous scroll over a streamed, bounded window |
| Drivers | downloaded per engine on first use | compiled in, works offline |
| Scrolling a 1 M-row result | not measured | 60 fps, memory independent of row count |
| Completion latency | not measured | p95 under 50 ms |
| CSV export, 100,000 rows | 3.1 s (about 32,000 rows/s) | 500 000 rows/s or more |
| CSV export, 5,000,000 rows | failed with default settings: the per-connection helper ran out of memory, 0 rows written | any size, flat memory |

How the DataGrip numbers were taken:

- Linux (Ubuntu 26.04), Intel i5-12600K, 62 GB RAM; DataGrip 2026.3 with default heap settings (`-Xmx2048m`), no extra plugins.
- Databases in local containers on loopback: PostgreSQL 17, MySQL 8.4, MariaDB 11.4, SQL Server 2022, MongoDB 8, Redis 8, plus a SQLite file.
- Start-up: time from launch to the main window being mapped, four warm runs.
- Memory: PSS of the whole process tree; idle value 30 s after start, loaded value after 93 minutes of use with eight data sources.
- Query times: the "execution" and "fetching" figures DataGrip prints in its own output log.
- Exports: a 9-column table (17.9 MB as CSV) and a 6-column table of 5 million rows, both to CSV from the table view, helper heap at its default (`-Xmx750m`). DataGrip's error message suggests raising that limit per data source; the large export was not retried with a bigger heap.
- The machine was under load and the display was software-rendered, so timings are upper bounds. Cold start, CPU use and anything that depends on painting were not measured.

These are a baseline for our own goals, not a benchmark of DataGrip. A fair side-by-side will be published once DataForge can run the same scenarios.

## Planned scope

| Area | First release (MVP) | Later |
|---|---|---|
| Engines | PostgreSQL, MySQL / MariaDB, SQLite | SQL Server, MongoDB, Redis, then ClickHouse, DuckDB, Oracle and others |
| Connections | Fields or URI, OS keychain for secrets, verified TLS, several connections at once | SSH tunnels, more authentication methods |
| Explorer | Lazy object tree, refresh, object search across connections | Folders, filters, documentation popups |
| SQL editor | Highlighting, completion for objects and columns, run statement / selection / file, cancel, transactions | Formatter, parameters, history, join suggestions from foreign keys, refactoring |
| Data grid | Streamed virtualised results, server-side sort and filter, inline editing with staged changes and SQL preview | Value panel, aggregates, column manager, related rows |
| Schema | Create and modify tables with live DDL preview | Other object editors, schema comparison, ER diagrams |
| Import / export | CSV, TSV, JSON, SQL inserts | CSV import with mapping, XLSX, native dump and restore |
| Plans | — | Explain plan tree and raw output |

DataGrip lists 54 engines (31 with complete support, 23 with basic support) because it connects through JDBC. DataForge uses native Rust drivers, so engines arrive one at a time; breadth is a long-term goal, not a launch feature.

## Design principles

- **The UI thread never waits.** All I/O runs on an async runtime; every long operation shows progress and can be cancelled.
- **Stream, don't load.** Results flow from the driver into a bounded window; memory does not grow with row count.
- **Show the SQL first.** Anything that changes data or schema is previewed before it runs.
- **Safe by default.** Secrets live only in the OS keychain. Connections carry an environment label; writes to production, and an `update` or `delete` without a `where` anywhere, ask for confirmation, and production drops nothing before its name is typed. Open transactions are always visible.
- **Plain files.** Queries are ordinary `.sql` files; connection definitions contain no secrets and can be shared.
- **No telemetry, no account.**

## Technology (proposed)

Rust · GPUI for the interface · Tokio · native drivers (`tokio-postgres`, `mysql_async`, `rusqlite`, later `tiberius`, `mongodb`, `redis`) · tree-sitter for highlighting · `russh` for tunnels · `keyring` for credentials · SQLite for local state.

The UI toolkit choice will be confirmed by a prototype on Linux, Windows and macOS before feature work starts.

## Roadmap

1. Prototypes: toolkit on three platforms, streaming PostgreSQL driver, UI/core boundary.
2. Connect and browse.
3. Query and results.
4. Edit data and tables — first public release.
5. SSH, SQL Server, formatter, import, plans — 1.0.
6. MongoDB, Redis, schema comparison, diagrams.

## Packages

`.github/workflows/release.yml` builds a `.deb` and an AppImage for Linux (x64, glibc 2.35 or newer), an `.msi` for Windows (x64) and a `.dmg` for macOS (Apple silicon and Intel). A manual run keeps them as workflow artifacts; a `v*` tag also puts them in a draft release with their SHA-256 sums.

They are not signed yet, so Windows SmartScreen and macOS Gatekeeper ask before the first start. On macOS, allow the app under System Settings → Privacy & Security.

To build and check the Linux ones locally:

```sh
cargo install cargo-packager --version 0.11.8 --locked
scripts/package-linux.sh dist
scripts/smoke-linux.sh "$(realpath dist/*.AppImage)"
```

The packager reads its settings from `crates/app/df-app/Cargo.toml`. A `-beta.1` suffix goes in the tag only: an `.msi` version is all numbers.

## Contributing

The project is not ready for outside contributions yet. Watch the repository for the first milestone.

## License

To be decided before the first code is published.

---

DataForge is an independent project. It is not affiliated with or endorsed by JetBrains. DataGrip is a trademark of JetBrains s.r.o.; it is named here only to describe what was measured. DataForge has its own design and shares no code or assets with it.
