# Changelog

## Unreleased

### Fixed

- An export over an existing file replaces it only once it ends well: a failed or stopped export leaves the old file as it was.
- An import into a SQL Server column of an alias type (`create type … from decimal(5,2)`) refuses a value its base type would round or cut.
- SQL Server table and column comments are read back, so the schema diagram and the table designer show them.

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
