# df-app

The DataForge desktop app, built on GPUI and `gpui-kit`. It drives `df-core` and
holds no SQL, catalog query or driver logic.

The window has the explorer in a left dock, the SQL consoles in the editor area, an
output dock at the bottom, a toolbar and a status bar. The toolbar opens a new console,
moves the active one into a group to the right of or below its own, and opens and closes
both docks. The status bar follows the console that has focus.

Every console has its own session, opened at its first run and ended when the console
closes. Run sends the statement under the caret, or the selection; Run script sends the
whole text. Both stop at the first failure, and Stop cancels only that console's run.

The output dock shows the focused console: a Messages log with one entry per statement
(start time in UTC, first line, rows, duration, server notices and error) and a tab per
result of the last run that returned rows. A table opened from the explorer has a tab of
its own there.

`Workspace::layout` captures the dock sizes, which docks are open, and the editor
area's tabs and splits, and `Workspace::restore` applies them. The layout is not written
to disk yet, and it carries neither a console's text nor its output.

It connects to one fixed development data source, the `dfaudit-pg-a` container
(`src/dev_source.rs`).

```sh
cargo run --release -p df-app
```

Building on Linux needs the xkbcommon, Wayland, XCB and fontconfig development
packages; `.github/workflows/ci.yml` lists them.
