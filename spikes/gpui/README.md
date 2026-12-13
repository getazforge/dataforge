# GPUI spike (decision O-02)

Throwaway code to decide whether DataForge's UI is built on GPUI and
`gpui-kit` 0.13. It is its own Cargo workspace on Rust 1.100, so the main
workspace and CI never build it.

A window with a dock holds three panels. By default they drive the headless
core (`df-core`) against the `dfaudit-pg-a` container (milestone M0):

- **Explorer**: the schemas; a schema's tables, views and routines load when it
  is expanded. Clicking a table or view opens it in the grid.
- **Console**: SQL editor with Tree-sitter highlighting. **Run** sends the
  statement under the caret, or the selection, to a query tab; **Stop** cancels
  it on the server.
- **Grid**: an open table, read 200 rows at a time through `TableGrid` as the
  user scrolls, with at most six pages held; or a query's first 500 rows; the
  line above it shows progress and server errors.

The core runs on a Tokio runtime of its own thread (`src/backend.rs`). The UI
sends it commands over a channel and awaits each answer on a oneshot in a GPUI
task, so no frame waits on the network. The explorer, the open table and the
console each have their own session, so a long query never holds up browsing.

`--synthetic` shows synthetic data instead, as the frame-time benchmarks below
do: 10 schemas of 10 000 tables (100 010 tree nodes, all expanded), a
5 000-statement script, and 10 000 000 rows x 200 columns computed from their
coordinates.

```sh
CARGO_TARGET_DIR=~/.cache/dataforge-target cargo build --release
~/.cache/dataforge-target/release/df-spike-gpui                         # interactive, live
~/.cache/dataforge-target/release/df-spike-gpui --synthetic             # interactive, synthetic
~/.cache/dataforge-target/release/df-spike-gpui --bench grid-scroll     # or grid-jump, tree, typing, live
```

A benchmark waits 2 s, runs 600 steps 8 ms apart, and prints GPUI's own
frame trace: frames drawn, the presented rate, draw cost percentiles, and
resident memory before and after. GPUI skips frames for a window that is not
visible, so keep the window in front while it runs.

`./bench.sh [rounds] [scenario...]` runs the synthetic scenarios (or the ones
named) on a private Xvfb display with
`WAYLAND_DISPLAY` unset, so no window appears on the desktop (GPUI picks
Wayland whenever that variable is set). Draw cost is the CPU work of
`Window::draw` (layout and scene building); Xvfb has no GPU, so presentation
runs in software at about 21 frames per second and several steps share a frame.

## Results (Linux, 2026-12-10)

Release build, Rust 1.100, gpui-kit 0.13.0, grid of 10 M x 200, 16 cores with
a load average of 7-13 from other work, three rounds of 600 steps each.

| Scenario | Draw p50 | p95 | p99 | Max |
|---|---|---|---|---|
| grid-scroll (3 rows per step) | 2.2-4.4 ms | 3.5-7.7 ms | 4.6-8.5 ms | 9.1 ms |
| grid-jump (scattered rows across 10 M) | 3.6-6.7 ms | 5.3-7.8 ms | 6.1-8.4 ms | 9.0 ms |
| tree (100 010 nodes) | 1.7-2.7 ms | 2.6-3.1 ms | 2.7-3.2 ms | 3.5 ms |
| typing with completion | 1.3-1.5 ms | 1.8-2.3 ms | 2.1-2.8 ms | 7.5 ms |

The ranges cover the native Wayland window on the desktop (AMD RX 570,
213 MB resident) and the Xvfb runs (software Vulkan, 280 MB). Scrolling
10 M rows adds at most 6 MB. Building the 100 010-node tree takes 17-22 ms.
The stripped binary is 58 MB (18 MB gzipped).

Not measured here: IME input, accessibility, Windows and macOS.

## Live core (2026-12-13)

`./bench.sh 3 live` on Xvfb, load average 9-11. The `live` scenario lists the
schemas, expands `sales`, opens `sales.orders` (100 000 rows), scrolls 4 000
rows down and back to the top, then runs `select pg_sleep(5)` from the console
while typing a character every 8 ms, stops a `pg_sleep(30)` after 1 s, and runs a
statement on a missing table.

| Phase | Draw p50 | p95 | p99 | Max | Longest step gap |
|---|---|---|---|---|---|
| scroll `sales.orders`, pages read meanwhile | 2.8 ms | 4.3-4.7 ms | 4.8-5.0 ms | 5.3 ms | 15.6 ms |
| typing while `pg_sleep(5)` runs | 0.8 ms | 0.9-1.2 ms | 1.3 ms | 1.5 ms | 12.9 ms |

A step is scheduled every 8 ms; the step gap is the longest wait between two, so
a UI thread blocked on I/O would show there. Scrolling 4 000 rows holds at most
1 200 rows (six pages); the dropped first page is read again on the way back.
Stop ends the statement 20 ms after it is pressed, with
`[57014] canceling statement due to user request`; the missing table shows
`[42P01] relation "no_such_table" does not exist`. Resident memory: 234 MB.
