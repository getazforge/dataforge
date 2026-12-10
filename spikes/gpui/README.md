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

`./bench.sh [rounds]` runs every scenario on a private Xvfb display with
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
