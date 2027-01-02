<img src="crates/app/df-app/assets/icon/dataforge.svg" alt="" width="112">

# DataForge

A native, cross-platform, open-source database IDE written in Rust. Part of the AZForge family, next to FileForge.

DataForge aims to cover the database workflows people use JetBrains DataGrip for (connect, browse, query, edit data, change schemas, import and export) in a single native binary that starts fast and stays small.

![A query on a sample shop, with its rows below and the tables on the left](.github/assets/screenshot.png)

> **Status: beta.** Do not use it on data you cannot afford to lose. [CHANGELOG.md](CHANGELOG.md) lists what each version does and its known limits.

## Install

Download the file for your system from the [releases page](https://github.com/getazforge/dataforge/releases).

| System | File | First start |
|---|---|---|
| Windows (x64) | `.msi` | SmartScreen: *More info*, then *Run anyway* |
| macOS (Apple silicon or Intel) | `.dmg` | *System Settings → Privacy & Security*, then *Open Anyway* |
| Debian, Ubuntu (x64, glibc 2.35 or newer) | `.deb` | `sudo apt install ./dataforge_*.deb` |
| Other Linux (x64, glibc 2.35 or newer) | `.AppImage` | `chmod +x` it, then run it; `--cli` runs `dataforge-cli` from it |

Windows and macOS ask because the installers are not signed yet. To start, open the data sources and add one.

## What works

Engines: PostgreSQL, MySQL, MariaDB, SQLite, SQL Server, MongoDB and Redis. The drivers are compiled in.

| In the desktop app | Engines and notes |
|---|---|
| Saved data sources, several connected at once, connection test, passwords in the OS keychain or not stored | all |
| TLS | PostgreSQL, Redis, SQL Server, MongoDB. New PostgreSQL, Redis and SQL Server connections to another machine check the certificate; MongoDB only against a CA file, when asked. PostgreSQL and Redis can also trust one refused certificate for one data source. **Not MySQL or MariaDB** |
| SSH tunnel with a key file, a password or an SSH agent | all server engines |
| Data sources made from SQL files | their objects in the explorer |
| Explorer: object tree, schema chooser, filter, find object | contents depend on the engine |
| Consoles: run statement, selection or script, stop, auto or manual commit, isolation level, history, query files | SQL engines, MongoDB and Redis; some actions are SQL only |
| Completion of columns, tables and joins; unknown table marks | PostgreSQL, MySQL, MariaDB, SQL Server. MongoDB: collections, methods and fields. SQLite: keywords |
| Data grid: paged results, server-side filter and sort, staged edits with preview, follow foreign keys, aggregates | SQL tables; MongoDB collections have their own editing |
| Redis key viewer | hash fields can be edited, the rest is read-only |
| Create and change tables in a designer with a live SQL preview; drop, truncate, rename; generate DDL | SQL engines |
| Schema diagram: tables, views and foreign keys, automatic layout, notes, export as SVG | SQL engines; the layout is not kept once the tab is closed |
| Explain plan | tree: PostgreSQL, MySQL, SQL Server; raw text: PostgreSQL, MySQL |
| Import a CSV, TSV or JSON file into a new or existing table | PostgreSQL, SQLite, SQL Server, MySQL, MariaDB |
| Export with a preview: CSV, TSV, custom CSV formats, JSON, XLSX, Markdown, SQL `INSERT` | no `INSERT` for MongoDB |
| `dataforge-mcp`: lets an AI assistant read the data sources you allow, over MCP. Off until you turn it on; it never changes a database or sees a password. It can add a data source and edit the ones you allow | SQL engines |
| `dataforge-cli`: lists, adds and tests the saved data sources from a terminal (`sources add` takes a CA file with `--root-cert` for `verify-ca` and `verify-full`), runs queries on them as a table, CSV or JSON, and exports a table or a query to a CSV, JSON, XLSX, SQL `INSERT` or Markdown file. It only reads unless a query is given `--write`. The `.deb` and the `.msi` put it on the `PATH` | all; every Redis command needs `--write`, MongoDB and Redis show up to 10,000 rows, and a MongoDB export takes a query of up to 10,000 rows |
| Command palette, settings, light and dark themes, saved layouts | |
| Confirmation before writes to a production data source, and before `update` or `delete` without `where` | |

## Build from source

Install [rustup](https://rustup.rs); `rust-toolchain.toml` selects the Rust version.

**Linux** (Debian or Ubuntu names), plus a C toolchain:

```sh
sudo apt-get install -y libfontconfig1-dev libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
cargo run --release -p df-app
```

**Windows and macOS** need no packages beyond what CI's runners ship with (Visual Studio Build Tools on Windows, Xcode on macOS):

```sh
cargo run --release -p df-app
```

CI runs the tests on Linux and Windows for every pull request, and on macOS once a day and before a release.

## Tests

```sh
cargo test --workspace
```

Tests that need a database server skip themselves or are ignored. `.github/workflows/ci.yml` shows how to run each driver's tests against a live server (`DF_TEST_*` variables).

The conformance suite ([`tests/conformance`](tests/conformance/README.md)) runs cases against the core and real servers. It needs Docker with Compose, the PostgreSQL 17 client tools and the MySQL 8.4 client on `PATH`, and a throwaway certificate and SSH key:

```sh
export DFAUDIT_HOME="$HOME/.cache/dataforge-audit"
mkdir -p "$DFAUDIT_HOME/certs" "$DFAUDIT_HOME/ssh"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj /CN=localhost \
  -keyout "$DFAUDIT_HOME/certs/server.key" -out "$DFAUDIT_HOME/certs/server.crt"
ssh-keygen -q -t ed25519 -N "" -C dfaudit -f "$DFAUDIT_HOME/ssh/id_ed25519"
cargo run --release -p df-conformance               # all cases
cargo run --release -p df-conformance -- --case 'GRD*'
```

It starts the containers it needs, on loopback ports, with synthetic data.

## Performance

The DataGrip column was measured. A DataForge result is a limit that the named conformance case enforces on the core, without painting the window; everything else is still a target.

| Metric | DataGrip 2026.3 (measured) | DataForge result | DataForge target |
|---|---|---|---|
| Warm start to main window | 2.1–3.7 s | | under 300 ms |
| Idle memory, no connections | 1.8–2.0 GB | | under 150 MB |
| Memory per extra SQL connection | 130–270 MB (a separate JVM each) | ten idle connections add at most 150 MB (`CON-015`) | under 15 MB |
| Memory with 8 connections open | 6.1 GB across 11 processes | | under 400 MB in one process |
| First 500 rows of a 5 M-row table, warm | 308–323 ms (server time 1–2 ms) | | under 50 ms |
| First 500 rows of a small table (`sales.orders`) | not measured | under 100 ms (`GRD-001`) | |
| First page of a 200-column table, warm | 350–438 ms | | under 50 ms |
| One-row result (any engine) | about 300 ms minimum | | one frame after the server answers |
| Large results | pages of 500 rows | jumping to row 5,000,000 adds at most 50 MB and holds at most 5,000 rows (`GRD-002`) | continuous scroll over a streamed, bounded window |
| Drivers | downloaded per engine on first use | compiled in, work offline (`CON-007`) | |
| Scrolling a 1 M-row result | not measured | | 60 fps, memory independent of row count |
| Completion latency | not measured | p95 under 50 ms (`EDT-004`) | |
| CSV export, 100,000 rows | 3.1 s (about 32,000 rows/s) | | 500,000 rows/s or more |
| CSV export, 5,000,000 rows | failed with default settings: the per-connection helper ran out of memory, 0 rows written | completes, memory grows at most 50 MB (`IOX-001`) | |

`scripts/measure-app.py` measures start-up, idle memory and idle CPU of the release app on Linux, on a private Xvfb display with software rendering. It needs Xvfb and a Vulkan driver, and CI runs it on every pull request:

```sh
cargo build --release -p df-app
scripts/measure-app.py
```

How the DataGrip numbers were taken:

- Linux (Ubuntu 26.04), Intel i5-12600K, 62 GB RAM; DataGrip 2026.3 with default heap settings (`-Xmx2048m`), no extra plugins.
- Databases in local containers on loopback: PostgreSQL 17, MySQL 8.4, MariaDB 11.4, SQL Server 2022, MongoDB 8, Redis 8, plus a SQLite file.
- Start-up: time from launch to the main window being mapped, four warm runs.
- Memory: PSS of the whole process tree; idle value 30 s after start, loaded value after 93 minutes of use with eight data sources.
- Query times: the "execution" and "fetching" figures DataGrip prints in its own output log.
- Exports: a 9-column table (17.9 MB as CSV) and a 6-column table of 5 million rows, both to CSV from the table view, helper heap at its default (`-Xmx750m`). DataGrip's error message suggests raising that limit per data source; the large export was not retried with a bigger heap.
- The machine was under load and the display was software-rendered, so timings are upper bounds. Cold start, CPU use and anything that depends on painting were not measured.

These are a baseline for our own goals, not a benchmark of DataGrip. The two columns were not measured the same way; a side-by-side will follow once DataForge can run the same scenarios.

## Done and next

| Area | Done | Next |
|---|---|---|
| Engines | PostgreSQL, MySQL, MariaDB, SQLite, SQL Server, MongoDB, Redis | ClickHouse, DuckDB, Oracle and others |
| Connections | Several data sources at once, fields or URL, keychain, TLS, SSH tunnels | TLS for MySQL and MariaDB |
| Editor | Highlighting, completion, run and stop, transactions, reformat, history | Completion of tables and columns on SQLite |
| Data and schema | Grid editing, table editor, explain plans, export, native dump and restore, schema comparison, schema diagrams | Saved diagrams |
| Distribution | Unsigned installers for Linux, Windows and macOS | Signed installers |

DataForge uses native Rust drivers instead of JDBC, so engines arrive one at a time; breadth is a long-term goal.

## Design principles

- **The UI thread never waits.** All I/O runs on an async runtime, and long operations can be cancelled.
- **Stream, don't load.** Large results are read in pages; memory does not grow with row count.
- **Show the SQL first.** Drop, truncate and rename show their statement before running it; grid edits are staged and can be previewed before submitting.
- **Safe by default.** Passwords live only in the OS keychain or are not stored. Production data sources ask before writes.
- **Plain files.** Queries are ordinary `.sql` files; data source definitions contain no secrets.
- **No telemetry, no account.**

## Technology

Rust, [GPUI](https://www.gpui.rs) through `gpui-kit`, Tokio, native drivers (`tokio-postgres`, `mysql_async`, `rusqlite`, `tiberius`, `mongodb`, `redis`), `russh` for tunnels and `keyring` for credentials. The layout of the workspace is described in [`CLAUDE.md`](CLAUDE.md).

## Packages

`.github/workflows/release.yml` builds a `.deb` and an AppImage for Linux (x64, glibc 2.35 or newer), an `.msi` for Windows (x64) and a `.dmg` for macOS (Apple silicon and Intel). A manual run keeps them as workflow artifacts; a `v*` tag also puts them in a draft release with their SHA-256 sums and the version's notes from `CHANGELOG.md`. The tag must name the version in `Cargo.toml`, which is the only place to change it.

Each one holds the app, `dataforge-mcp`, `dataforge-cli` and the licences of what they are built with (`about.toml`, `about.hbs`).

To build and check the Linux ones locally:

```sh
cargo install cargo-packager --version 0.11.8 --locked
cargo install cargo-about --version 0.9.3 --locked --features cli
scripts/package-linux.sh dist
scripts/smoke-linux.sh "$(realpath dist/*.AppImage)"
```

The packager reads its settings from `crates/app/df-app/Cargo.toml`. A `-beta.1` suffix goes in the tag only: an `.msi` version is all numbers.

## Contributing

The project is not ready for outside contributions yet.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.

---

DataForge is an independent project. It is not affiliated with or endorsed by JetBrains. DataGrip is a trademark of JetBrains s.r.o.; it is named here only to describe what was measured. DataForge has its own design and shares no code or assets with it.
