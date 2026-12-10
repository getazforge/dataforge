# GPUI spike (decision O-02)

Throwaway code to decide whether DataForge's UI is built on GPUI and
`gpui-kit` 0.13. It is its own Cargo workspace on Rust 1.100, so the main
workspace and CI never build it.

A window with a dock holds three panels:

- **Explorer**: 10 schemas of 10 000 tables (100 010 tree nodes, all expanded).
- **Console**: SQL editor with Tree-sitter highlighting, a 5 000-statement
  script and completion of keywords and table names.
- **Grid**: 10 000 000 rows x 200 columns; every cell is computed from its
  coordinates.

```sh
CARGO_TARGET_DIR=~/.cache/dataforge-target cargo build --release
~/.cache/dataforge-target/release/df-spike-gpui                         # interactive
~/.cache/dataforge-target/release/df-spike-gpui --bench grid-scroll     # or grid-jump, tree, typing
```

A benchmark waits 2 s, runs 600 steps 8 ms apart, and prints GPUI's own
frame trace: frames drawn, the presented rate, draw cost percentiles, and
resident memory before and after. GPUI skips frames for a window that is not
visible, so keep the window in front while it runs.

`./bench.sh [rounds]` runs every scenario on a private Xvfb display, so no
window appears on the desktop. Draw cost is the CPU work of `Window::draw`
(layout and scene building) and does not depend on the display; the presented
rate does, so on Xvfb it only shows that frames kept flowing.

## Results (Linux, 2026-12-10)

Release build, Rust 1.100, gpui-kit 0.13.0, 16 cores with a load average of
8-13 from other work, grid of 10 M x 200, three rounds of 600 steps:

| Scenario | Draw p50 | p95 | p99 | Max | RSS |
|---|---|---|---|---|---|
| grid-scroll (3 rows per step) | 2.2-3.2 ms | 3.5-6.1 ms | 4.6-6.6 ms | 7.2 ms | 213 MB, +0 |
| grid-jump (scattered rows across 10 M) | 3.6-3.9 ms | 6.3-6.8 ms | 6.8-7.5 ms | 8.7 ms | 213 MB, +1 |
| tree (100 010 nodes) | 1.7-1.8 ms | 2.7-2.9 ms | 2.9-3.1 ms | 3.5 ms | 213 MB, +1 |
| typing with completion | 1.3-1.4 ms | 1.9-2.1 ms | 2.2-2.4 ms | 7.5 ms | 213 MB, +2 |

Building the 100 010-node tree takes 17-22 ms. The stripped binary is 58 MB
(18 MB gzipped).

Open points:

- In some runs the window was reported hidden part-way through and GPUI stopped
  drawing (seen on the desktop and under `xvfb-run`, never with the plain Xvfb
  of `bench.sh`). The cause is not known yet.
- gpui-kit 0.13 builds for X11 only; on Wayland it runs through XWayland.
- Not measured here: IME input, accessibility, Windows and macOS.
