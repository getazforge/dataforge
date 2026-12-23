# df-app

The DataForge desktop app, built on GPUI and `gpui-kit`. It drives `df-core` and
holds no SQL, catalog query or driver logic.

The window has the explorer in a left dock, the SQL console in the editor area, the
output of a run in a bottom dock, a toolbar that opens and closes both docks, and a
status bar. `Workspace::layout` captures the dock sizes and which docks are open, and
`Workspace::restore` applies them. The layout is not written to disk yet.

It connects to one fixed development data source, the `dfaudit-pg-a` container
(`src/dev_source.rs`).

```sh
cargo run --release -p df-app
```

Building on Linux needs the xkbcommon, Wayland, XCB and fontconfig development
packages; `.github/workflows/ci.yml` lists them.
