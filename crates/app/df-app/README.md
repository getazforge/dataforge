# df-app

The DataForge desktop app, built on GPUI and `gpui-kit`. It drives `df-core` and
writes no SQL, catalog query or driver logic.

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

Right-clicking a schema, table, view, materialized view or routine opens its menu, built
from the core's command registry; the commands the app cannot run yet are disabled. Drop,
Truncate and Rename open a dialog with the statement to be run, and send it on a session
of the explorer's own. While it runs, the dialog's Cancel stops it on the server.

The keymap's Find action chord opens the command palette, and Find object opens it with
`@` typed. Without the `@` it lists the core's commands; those on an object apply to the
explorer's selection, and those the app cannot run are disabled. After `@` it searches the
objects of the schemas the explorer has listed, never the server: Enter shows the object in
the tree and Ctrl+Enter opens a table's or view's data. Recently used commands are kept
only while the window lives.

The palette also saves the two docks' sizes and which of them are open as named layouts.
"Save layout as…" asks for a name and makes that layout the current one, "Save layout
changes" writes the docks into the current one, and "Restore current layout" brings it back.
"Layouts…" lists them, the current one marked, to apply, rename or delete. Applying one
does not make it current. They are shared by every project, in `layouts.json` in the
configuration folder below; a file that cannot be loaded is reported and never written over.

`Workspace::layout` captures the dock sizes, which docks are open, and the editor
area's tabs and splits, and `Workspace::restore` applies them. The layout is not written
to disk yet, and it carries neither a console's text nor its output.

What does survive a restart is each console's text, caret and data source name, in tab
order. They are saved when the window closes or the app quits, not while you type, and
opening them runs nothing. Splits and console titles are not kept. The file is
`projects/default.json` in `$XDG_CONFIG_HOME/dataforge` (or `~/.config/dataforge`) on
Linux, `~/Library/Application Support/DataForge` on macOS and `%APPDATA%\DataForge` on
Windows. A file that cannot be loaded is reported and never written over. Every console
still runs on the development data source, even one saved under another name.

It connects to one fixed development data source, the `dfaudit-pg-a` container
(`src/dev_source.rs`).

```sh
cargo run --release -p df-app
```

Building on Linux needs the xkbcommon, Wayland, XCB and fontconfig development
packages; `.github/workflows/ci.yml` lists them.
