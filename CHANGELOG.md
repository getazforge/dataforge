# Changelog

## Unreleased

### Fixed

- **A quote inside a CSV or TSV field is kept**, on import and on grid paste: `say "hi"` lost its quotes and `5" pipe` was refused. A quote now quotes only as the first character of a field.

## 0.1.3

Schema diagrams, a command line, and more ways to reach a server: SSH passwords, passphrases and agents, and trust for a single certificate. Data sources, passwords, open tabs, history and settings from earlier versions stay as they were.

### Changed

- **Tab in a console inserts 4 spaces**, the indent size of Settings. It was 2.
- **In manual mode, MySQL, MariaDB and SQLite keep the transaction open after a failed statement**, as the server does. Commit then stores the rows written before the error. It was refused.
- **JSON exports write numbers as numbers on every engine.** Outside PostgreSQL they were written as text.
- **Explain picks its statement as Execute does**, and asks when the caret is between several.

### New

**Schema diagram**

- *Diagram*, in a schema's menu, draws its tables, views and foreign keys in a tab, on the SQL engines.
- Move the cards or lay them out automatically, zoom, add notes, choose what the cards show, and add a column to a table.
- Export it as SVG. A diagram's layout is not kept once its tab is closed.

**Command line**

- `dataforge-cli` comes with the app. It lists, adds and tests the saved data sources, runs queries on them, and exports a table or a query to CSV, JSON, XLSX, SQL `INSERT` or Markdown.
- It only reads, unless a query is given `--write`. Passwords are asked for on the terminal or read from the keychain.
- The `.deb` and the `.msi` put it on the `PATH`. With the AppImage, run `./dataforge_0.1.3_x86_64.AppImage --cli`.

**Connections**

- SSH tunnels with a password, a key with a passphrase, or the keys of an SSH agent, and a test of the tunnel alone.
- When PostgreSQL or Redis refuses a server's certificate, you can trust that one certificate for that data source. Any other is still refused.
- A CA file for MongoDB in its form.
- The explorer's menu creates, renames, duplicates, colours and removes data sources.

**Consoles and settings**

- Completion of tables after `insert into`, `update` and `delete from`, of the columns of an `insert`, and of functions and procedures.
- *Complete code*, on Ctrl+Space. On macOS its default, Command+Space, belongs to Spotlight: give it another in Settings.
- Editor options: soft wrap, line numbers, indent with tabs, complete while typing, close brackets and quotes, highlight the current statement.
- Undo, redo, cut, copy and paste in the Edit menu, and shortcuts for the Explorer, Files and Output windows.

**Data and tables**

- Paste cells into the grid, as pending edits.
- The table designer shows all the columns of a table in one grid to edit.

### Fixed

- Imports into SQL Server and SQLite, and into PostgreSQL domains, refuse a value the column would round or cut, and name its row and column. They changed it without a word.
- An export over an existing file replaces it only once it ends well: a failed or stopped export leaves the old file as it was.
- A restore names every database its script writes to, also with the `use` lines of MySQL and MariaDB.
- Two dumps or restores at once each have their own Output tab.
- PostgreSQL dates past the year 9999 or before year 1 read as PostgreSQL prints them.
- A PostgreSQL tab stayed marked as failed after `rollback to savepoint`.
- A script that fails after `commit and chain` says what it had already stored.
- Structure compare leaves out what needs a column you leave out. On PostgreSQL it took 40 seconds to compare 2,000 tables, and now takes one or two.
- The script of a PostgreSQL table keeps the start, step and bounds of its identity columns.
- On MySQL and MariaDB, the designer can change the key of an auto-increment column.
- SQL Server table and column comments show in the diagram and the table designer.

### Known limits

- **MySQL and MariaDB still have no TLS.** An open padlock marks them when they are on another machine.
- An SSH server that only takes keyboard-interactive logins refuses a password.
- A PostgreSQL dump or restore with a trusted certificate also accepts another one signed by its key.
- On MySQL and MariaDB, a key change that removes `auto_increment` and gives it back numbers on from the highest id left, so the ids of deleted last rows can be used again.
- A data source with an SSH password or agent opens in earlier versions, but cannot connect there.

The other limits of 0.1.0 still apply. The installers are not signed: see the [first start on each system](https://github.com/getazforge/dataforge#install) in the README.

## 0.1.2

Settings, data sources and the table designer in windows of their own, dump and restore, structure compare, and much more in the grid and the consoles. Data sources, passwords, open tabs, history and settings from 0.1.0 and 0.1.1 stay as they were.

### Changed: new Redis and SQL Server connections check the server

A new Redis or SQL Server data source on another machine now uses TLS and checks the server's certificate, as PostgreSQL has done since 0.1.1. **Data sources saved with an earlier version keep the mode they have.**

- **Redis:** a server without TLS is refused, also when you paste a `redis://` URL. To connect to one, turn TLS off in the SSL section.
- **SQL Server:** a server that uses the certificate it made for itself is refused. Choose *Require*, which encrypts without checking the certificate, or give the server one that your system or a CA file vouches for.

### New

**Windows**

- Settings, Data sources and the table designer open in their own windows, which remember their size and place.
- **Dump** and **Restore** for PostgreSQL, MySQL and MariaDB, with the tools installed on your machine. A plain PostgreSQL script that could run programs or use files is refused before it starts, and the confirmation names the database it really connects to.
- **Compare structure** of two schemas, with the script of the differences you choose.
- **Open sessions:** a list of them, to see and close what is connected.

**Consoles**

- Two panes side by side or one above the other, which can show the same console.
- Values for query parameters such as `:name`, asked for before the run.
- The isolation level, next to the transaction mode.
- Each statement of the last run shows its result and time.
- Execute asks which statement to run when the caret is between several.
- Completion of column names without the table, and of the current database's tables on MySQL and MariaDB.
- Rename and duplicate a console from its tab. A name you give comes back after a restart.
- Folders of the disk can be attached to Files.

**Data**

- Order and filter a table from its headers and cells.
- Go from a cell to the rows it points to, or to those that point to it.
- A panel that shows a long value whole, with JSON and XML indented.
- Average, minimum, maximum and median of the selected cells.
- Import into MySQL and MariaDB, and an option to skip the refused rows and list them.
- Export to XLSX. Null and an empty text both give an empty cell.

**Table designer**

- Identity and auto-increment columns, key names, and what a foreign key does on delete and on update.

**Settings and AI assistants**

- Keyboard shortcuts can be changed.
- `dataforge-mcp` can test a data source, give the DDL of views, indexes and routines, search for objects and read the next page of a result. It can also edit a data source whose AI access is on, never its password. Changing the server or weakening the encryption turns that access off.

### Fixed

- An import into PostgreSQL or SQL Server refuses a value the column would round or cut, and names its row and column. It was changed without a word.
- Stop on MySQL and MariaDB could interrupt the next statement.
- Closing a session with a statement running in manual mode asks first. It rolled the transaction back without a word.
- A script that ends with its own `commit` is reported as committed.
- PostgreSQL `infinity` dates read as `infinity`.
- *Find usages* did not answer to its keys on GNOME and KDE. It is now Alt+Shift+F7 there.

### Known limits

- **MySQL and MariaDB still have no TLS.** An open padlock marks them when they are on another machine.
- On MongoDB, *Verify CA and host* fails for a data source made from the form, which has no field for the CA file yet.
- Imports into SQL Server and SQLite can still round a value with more decimals than the column holds.

The other limits of 0.1.0 still apply. The installers are not signed: see the [first start on each system](https://github.com/getazforge/dataforge#install) in the README.

## 0.1.1

Safer connections, and clearer windows to create tables, import, export and change settings. Data sources, passwords, open tabs, history and settings from 0.1.0 stay as they were.

### Changed: new PostgreSQL connections check the server

A new PostgreSQL data source on another machine now uses TLS and checks the server's certificate against the ones your system trusts. A server with a self-signed certificate, or with no TLS, is refused with the reason. To connect to one, choose its CA file or another mode in the SSL section. **Data sources saved with 0.1.0 keep the mode they have.**

### New

- **Tables:** a designer to create and change them, with columns, keys, foreign keys, indexes and checks in a tree, and the SQL as you type. Dropping a column also drops the expression indexes that use it.
- **Import:** a window with the first rows and the choice of columns. It can create the table too, with proposed types you can change, on PostgreSQL, SQLite and SQL Server.
- **Export:** a window with the format, its options and a preview, to a file or to the clipboard.
- **Data sources and Settings:** complete forms in a full tab, and a page that lists the shortcuts. The connection test says what failed, and the text can be copied.
- **An open padlock** marks the data sources whose connection to another machine is not encrypted.

### Fixed

- Go to definition on SQL Server opened a table of the current database for a name that points to another one, such as `other.dbo.orders`.
- Importing a JSON file read all of it into memory. A file of 500 MB now takes about 12 MB of memory instead of 5 GB.
- The Output panel no longer takes room in tabs that have no use for it.

### Known limits

Those of 0.1.0 still apply, except the one on PostgreSQL connections that were not encrypted by default. MySQL, MariaDB and Redis still have no TLS, and TLS to SQL Server does not check the certificate.

The installers are not signed. See the [first start on each system](https://github.com/getazforge/dataforge#install) in the README.

## 0.1.0

The first version of DataForge, a native database IDE for Linux, Windows and macOS. It is a beta: do not use it on data you cannot afford to lose.

### What works

**Engines and connections**

- PostgreSQL, MySQL, MariaDB, SQLite, SQL Server, MongoDB and Redis, with the drivers built in. Nothing is downloaded on first use.
- Several data sources connected at once, each with its own colour, environment and place in the list.
- New data sources from fields, a URL or a pasted URI, with a connection test and driver properties.
- Passwords in the system's keychain, or not stored and asked for when needed. They are never written to a file.
- SSH tunnels for the server engines, and TLS for PostgreSQL, SQL Server and MongoDB.
- A read-only mode per data source, except on SQL Server and Redis.
- Data sources made from SQL files, whose objects show in the explorer without a server.

**Explorer**

- Schemas, tables, views, routines, columns, keys and indexes, with a filter, a choice of schemas and a search for objects over all connected data sources.
- Create and alter tables. Drop, truncate and rename, which show their SQL first. Generate DDL. These are for the SQL engines.
- MongoDB collections and Redis keys. Redis keys open in a viewer, where hash fields can be edited.

**Consoles**

- Run a statement, a selection or a whole script, stop it, and commit by hand or automatically. An open transaction shows on its tab.
- Completion of tables, columns and joins, and marks on unknown tables, on PostgreSQL, MySQL, MariaDB and SQL Server. MongoDB completes collections, methods and fields; SQLite, keywords.
- Find and replace, line edits, reformatting in your code style, query files and a searchable history.
- Explain plans as a tree on PostgreSQL, MySQL and SQL Server, and as text on PostgreSQL and MySQL.

**Data**

- Tables of any size, read a page at a time, with filters and sorting done by the server.
- Edits, new, cloned and deleted rows are staged, previewed as SQL and sent together. Foreign keys can be followed.
- Record, tree and text views of the rows, and aggregates of a selection.
- Export to CSV, TSV, your own CSV formats, JSON, Markdown and SQL `INSERT`. Import of CSV, TSV and JSON into a table on PostgreSQL, SQLite and SQL Server.

**Safety**

- Writes to a data source marked as production are confirmed first. So are drops, and an `UPDATE` or `DELETE` without `WHERE`, on every data source.
- Open tabs and unsaved text come back after a crash.
- No telemetry and no account.

**AI assistants**

- `dataforge-mcp`, installed with the app, lets an assistant read the SQL data sources whose AI access you turn on, over MCP. It never changes a database or sees a password, and access is off until you turn it on. It can also save a new data source, for you to open and finish. Settings has the configuration to copy.

**The app**

- Command palette, settings, light and dark themes, and saved layouts.

### Known limits

**The installers are not signed**, so each system warns before the first start:

- **Windows:** SmartScreen says "Windows protected your PC". Choose *More info*, then *Run anyway*. The installer's publisher shows as unknown.
- **macOS:** the first start is refused because Apple could not verify the app. Open *System Settings → Privacy & Security* and choose *Open Anyway*.
- **Linux:** `apt` installs the `.deb` without a warning, though a software centre may call it third-party or potentially unsafe. The AppImage must first be made executable.

`SHA256SUMS` lets you check that a download is complete. It does not prove who made it.

**Packages**

- Linux and Windows packages are for x64 only, and Linux needs glibc 2.35 or newer. macOS has one package for Apple silicon and one for Intel.
- The AppImage needs at least one font installed.
- The app does not update itself.

**Connections**

- MySQL, MariaDB and Redis have no TLS, so reach a remote server through an SSH tunnel.
- New connections are not encrypted unless you choose a TLS mode in the SSL section, remote ones included.
- TLS to SQL Server encrypts the connection but does not check the server's certificate.

**Not implemented yet**

- Screens for dump and restore, schema comparison, ER diagrams and the value panel. The core has them, the app does not.
- Applying a data source made from SQL files to a database. The core does it, the app does not.
- Import into MySQL, MariaDB and MongoDB, and export to XLSX.
- Explain plans on MariaDB and SQLite.
- Editing Redis values other than hash fields.
- AI access to MongoDB and Redis.
- Tab splits and console titles are not restored when the app starts.
- Engines beyond the seven above.
