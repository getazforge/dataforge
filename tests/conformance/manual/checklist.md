# Manual checklist (UI-only parity rows)

Rows whose acceptance criterion cannot be checked through data or emitted SQL. Each entry: parity row, what to do, what must be true. A row listed here may also have automated cases; `runner/coverage.py` counts a P0/P1 row as covered when it has either.

Run against the `dfaudit` test environment (see `README.md`). Tick a box only after doing the step in a build of DataForge; record the build and date next to it.

## Application shell

- [ ] **DG-APP-001 Main window shell** — Start the app with one connection. Resize the explorer and the output dock, hide the output dock, quit, start again. *Must be true:* explorer, editor area and output dock are present on first start; after restart the sizes and the hidden state are as left.
- [ ] **DG-APP-004 Empty-state onboarding** — Start with an empty workspace. Click the PostgreSQL tile. *Must be true:* the explorer shows one tile per bundled engine instead of an empty tree; the connection dialog opens with PostgreSQL preselected and its default port filled in.
- [ ] **DG-APP-006 Notifications** — Run `select * from catalog.no_such_table` on pg-a, wait 30 s without touching the app, then open the log. *Must be true:* the error is still visible until dismissed; the same text is in the log with a timestamp and the connection name.
- [ ] **DG-APP-007 Status bar** — Open `sales.orders`, select the first 100 cells of `total`; then start `select pg_sleep(20)` in a console. *Must be true:* the status bar shows count 100 and sum 13560.00; the running statement is listed there and can be cancelled from the list.

## Connections

- [ ] **DG-CON-001 Engine catalogue** — Open the add-connection picker and type `sql`. *Must be true:* only engines that this build can connect to are listed; typing filters the list by name (PostgreSQL, MySQL, SQL Server, SQLite remain).
- [ ] **DG-CON-002 Connections dialog** — Create a connection to pg-a, duplicate it, rename the copy, move it above the original, edit the port without saving and try to close, then delete the copy. *Must be true:* each action is available; closing with an unsaved edit asks Save / Discard / Cancel; after delete only the original remains and still connects.
- [ ] **DG-CON-013 Connection colour and production guard** — Give pg-a a red tag and mark it as production; open a console and a table tab; run `update catalog.categories set name = name where id = 1`. *Must be true:* both tabs and the status bar carry the colour; the write asks for confirmation showing the statement and the connection name; Cancel sends nothing.

## Explorer

- [ ] **DG-EXP-002 Schema chooser** — On pg-a open the schema chooser, untick `perf`, tick it again. *Must be true:* the schema disappears from and returns to the tree at once; `select count(*) from pg_stat_activity where application_name = '<app>'` from another client shows no new session during the toggling.
- [ ] **DG-EXP-003 Explorer toolbar** — Hover every toolbar button; select a table and use each one. *Must be true:* every button has a tooltip with its shortcut; each acts on the selected node or is disabled when it does not apply.
- [ ] **DG-EXP-004 Table context menu** — Right-click a table, a view, a routine and a column. On the table choose Drop, then Cancel. *Must be true:* only commands that apply to that kind are listed; Drop shows the statement before running; after Cancel the table still exists.
- [ ] **DG-EXP-007 New object popup** — On schema `catalog` of pg-a and on database `shop` of mysql, open New and choose each entry in turn; cancel each. *Must be true:* every entry opens its editor or inserts a template that parses in that connection's dialect; nothing is created on cancel.

## Editor and grid

- [ ] **DG-EDT-011 Editor context menu** — Right-click with no selection, with a selected statement, and on a table name. *Must be true:* Execute acts on the statement under the caret or on the selection; go-to-object entries appear only on a resolvable name.
- [ ] **DG-GRD-012 Column management** — In `sales.orders` hide `shipping_address`, move `total` to the second position, pin `id`, scroll right, close and reopen the tab. *Must be true:* `id` stays visible while scrolling; after reopening, the hidden column is hidden and the order is kept.

## Workspace

- [ ] **DG-INF-001 Command palette** — Open the palette and type the name of five commands taken from different menus (e.g. commit, export, reformat, new console, settings). *Must be true:* each is found by name and runs from the palette; results appear as you type.
- [ ] **DG-INF-003 Tabs and splits** — Open two consoles, split right, move one tab to the other group, restart. *Must be true:* two groups with one tab each are restored.
- [ ] **DG-INF-005 Query files** — Create a query file, type `select 1;`, save, and read the file from a terminal. *Must be true:* it is a plain `.sql` file inside the workspace folder with exactly that text (UTF-8, no added header).

## Settings

- [ ] **DG-SET-001 Settings dialog** — Search for `null`, `font` and `page size`; change the page size and reset it. *Must be true:* each search finds the setting by its label; the change applies to the next opened grid without restart; reset restores the documented default.
- [ ] **DG-SET-003 Data editor settings** — With a grid of `sales.orders` open, change the NULL text and the grid font size. *Must be true:* the open grid shows the new NULL text and font at once.
- [ ] **DG-SET-004 CSV formats** — Create a CSV preset with `;` as separator. Open export to file, copy as, and import. *Must be true:* the preset is offered in all three; exporting `catalog.categories` with it gives 26 lines separated by `;`.
- [ ] **DG-SET-005 Appearance** — Switch between the light and the dark theme with a grid and an editor open; measure the contrast of body text, grid text, NULL text and disabled text. *Must be true:* the switch needs no restart; each measured pair meets WCAG AA (4.5:1, 3:1 for large text) in both themes.
- [ ] **DG-SET-009 Secret storage** — Save pg-a with its password in the keychain; switch storage to "do not store"; confirm; restart; connect. *Must be true:* a confirmation states that stored secrets will be removed; afterwards the keychain has no entry for the app and the password is asked on connect.
