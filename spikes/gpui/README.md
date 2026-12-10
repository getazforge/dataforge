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
