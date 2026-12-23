# df-app

The DataForge desktop app, built on GPUI and `gpui-kit`. It drives `df-core` and
holds no SQL, catalog query or driver logic.

The window has the explorer in a left dock, the SQL consoles in the editor area, the
output of a run in a bottom dock, a toolbar and a status bar. The toolbar opens a new
console, moves the active one into a group to the right of or below its own, and opens
and closes both docks. The status bar follows the console that has focus.

`Workspace::layout` captures the dock sizes, which docks are open, and the editor
area's tabs and splits, and `Workspace::restore` applies them. The layout is not written
to disk yet, and it does not carry a console's text.

Every console runs its statements through the core's one query tab and fills the one
output dock.

It connects to one fixed development data source, the `dfaudit-pg-a` container
(`src/dev_source.rs`).

```sh
cargo run --release -p df-app
```

Building on Linux needs the xkbcommon, Wayland, XCB and fontconfig development
packages; `.github/workflows/ci.yml` lists them.
