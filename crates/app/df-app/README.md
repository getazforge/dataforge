# df-app

The DataForge desktop app, built on GPUI and `gpui-kit`. It drives `df-core` and
writes no SQL, catalog query or driver logic.

The window has the explorer in a left dock, the SQL consoles in the editor area, an
output dock at the bottom, the query files in a dock on the right that starts closed, a
title bar and a status bar. The title bar holds the main
menu, behind its first button, the project's name, the toolbar and the window's own
buttons; macOS keeps its own. On X11 without a compositor the system draws its title bar
above ours. The toolbar opens a new console, the data sources and the settings, moves the
active console into a group to the right of or below its own, and opens and closes both
docks, as the strip on the left edge does. The strip on the right edge opens the files.
View > Tool windows lists the three with their shortcuts: a command opens its window and
focuses it, or hides the one that has the focus.

The status bar follows the console that has focus: its data source, database and name,
its caret and line separator, and whether the data source is connected.

The explorer's buttons follow the selection: create something, edit the data sources,
list the selected schema again; open a console, the selected table's data or its DDL; find
the open table in the tree, expand or collapse it and filter it by name. The filter only
knows the schemas that were listed. New lists what the engine can create. A table has a
dialog; the rest open a script in a new console, which runs nothing by itself. The "N of M"
badge above the schemas chooses which are shown, per data source; hiding one sends nothing
to the server.

The colours are in `assets/theme.json`, a dark and a light theme read through gpui-kit's
theme, and no view names one of its own except the logos'. A test holds every text of both
to WCAG AA. The app follows the desktop's until Settings says otherwise. The icons are
Lucide's, as gpui-kit bundles them under their ISC licence. A database engine is shown by
its logo, in its brand's colour, or a lighter tint of it on the dark theme;
`assets/engines/ENGINE-ICONS.md` says where the logos come from.

The settings tab lists the settings of `df-core`'s table by page, and finds one by its
label. A change is saved at once to `settings.json` in the configuration folder below, and
what is open follows it; `preferences` holds the settings for the whole app. The page size
is that of the next table opened. The CSV formats described there are offered by name to
copy and to export. The Passwords page says, per data source, whether its password is kept
in the OS keychain or not at all; to stop keeping it removes the stored one.

Every console has its own session, opened at its first run and ended when the console
closes. Run sends the statement under the caret, or the selection; Run script sends the
whole text. Both stop at the first failure, and Stop cancels only that console's run.

Right-clicking the editor moves the caret there, unless it is on the selection, and opens
its menu. Go to definition shows the object under the caret in the explorer, if its schema was listed;
Find usages searches the console's own text for the name.

The files dock lists the project's query files by data source. They are plain `.sql` files
under `queries/<project>/<data source>` in the configuration folder below. A file opens in
a tab that saves itself a second after the last edit, and when the tab or the window
closes. One that changed on disk is never written over without asking.

A grid's columns are moved and resized by their headers, and hidden, pinned or fitted from
the header's menu or the columns button. A table's layout is kept per data source; a
result's only while it is shown.

The view button shows the same rows as a table, a tree or CSV text, and transposes the
table and the text. Switching asks the server for nothing. The text has the page the
toolbar names, and is read-only; the other views are edited as the table is. The record,
on Ctrl+Shift+Enter, is the selected row as a form beside any of them.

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

The palette also saves the docks' sizes and which of them are open as named layouts.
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
Windows. A file that cannot be loaded is reported and never written over.

The app connects to one data source: the first by name of those saved in the data sources
tab, read at startup from `profiles/` in that folder. Every console runs on it, even one
saved under another name. Its password is read from the OS keychain each time a session
opens; one that is never stored is asked for each time, and one kept for the session once.
With no saved data source the explorer says so and Run is refused. A data source added or
changed in the tab is used after a restart, except its keychain password and where the
password is kept, which the next session reads.

```sh
cargo run --release -p df-app
```

Building on Linux needs the xkbcommon, Wayland, XCB and fontconfig development
packages; `.github/workflows/ci.yml` lists them.
