# sqlview

A browser and editor for SQLite files, written in Cute on Qt Widgets and Qt SQL.

## What it does

- Opens a database and lists its tables, views, indexes and triggers, each with its SQL.
- Shows the rows of a table or view a page at a time (100 to 5,000 rows), sorted by a
  click on a column header (ascending, descending, off), with a filter over each column.
- Edits cells, adds rows and deletes rows. Nothing is written until **Apply changes**
  (Ctrl+S), which writes everything in one transaction or nothing at all.
- Runs SQL with highlighting, history, several statements, run of the selection, a
  Stop button, the place of an error, the query plan, and export of the result.
- Imports CSV into a table or a new table, and exports the filtered rows as CSV.
- Makes databases and tables, and runs SQLite's integrity check.

## Build, run, test

```sh
make                        # in apps/sqlview
make run ARGS=data.db
make test
```

`make test` times a table of 20,000 rows. For 5,000,000 rows:

```sh
mkdir -p ../../build/large
QT_QPA_PLATFORM=offscreen SQLVIEW_ROWS=5000000 SQLVIEW_LARGE_DIR=$PWD/../../build/large \
    ../../build/apps/sqlview/sqlview.large_test
```

The CMake project also builds alone with `-DCMAKE_PREFIX_PATH=<repository>/cmake`. It
needs the Qt modules Widgets and Sql and Qt's SQLite driver.

`cutec` has no `import Qt.Sql` yet. `bindings/qt6/sql.cmake`, included by
`CMakeLists.txt`, makes the SQL declarations visible without an import.

## Keys

| Key | Does |
|-----|------|
| Ctrl+N, Ctrl+O, F5 | new database, open, reload |
| Ctrl+I, Ctrl+Shift+S | import CSV, export the table |
| Ctrl+T | new table |
| F2, Shift+F2 | edit the cell in place, edit it with its type |
| Ctrl+0 | set the selected cells to NULL |
| Ctrl+Ins, Ctrl+Del, Ctrl+Z | add a row, delete rows, revert rows |
| Ctrl+S | apply the changes |
| Ctrl+Return, Ctrl+E, Esc | run, explain, stop |

## How values are shown and kept

| Stored | Shown as |
|--------|----------|
| NULL | grey italic `NULL` |
| empty text | grey italic `(empty)` |
| text that reads as a number | green, in quotes: `"00042"` |
| number | right aligned |
| text with line breaks | one line with `↵` |
| blob | purple `blob, 16 bytes: 8950...` |

A cell is edited in place when a line edit can give it back unchanged. NULL, blobs and
text with line breaks or longer than 1,000 characters are edited in the dialog, which
also chooses the type. A value that is not touched there stays byte for byte as it was.

When a column's type would turn what you entered into something else (the text `007`
in an INTEGER column would become 7), the write is refused with that reason. The same
holds when a trigger rewrites the value you set.

## Safety

- Reading uses a connection that cannot write. Opening changes no byte and leaves no
  file beside the database. A write-ahead database with no `-wal` file is read with
  SQLite's `immutable` flag for that reason; when another program starts writing, the
  connection is opened again normally at the next read.
- A writing connection is opened for one change and closed again.
- Rows are addressed by row number or primary key. A view, a virtual table and a table
  without either are read only.
- Before writing, every changed row is read again inside the write lock and compared
  with what you saw. A row that another program changed or deleted is not overwritten
  without asking.
- A journal left by a program that died is undone only after you agree, because
  that writes to the file.
- A statement that writes is read to its last row even past the row limit, so that a
  commit that fails is reported. Stop takes effect before the next statement then.
- An export never replaces the open database or its journal files.
- Names are quoted and values are bound as parameters.
- `trusted_schema` is off, so views and triggers cannot call unsafe functions, and
  extension loading stays off. Foreign keys are enforced, including their cascades.

## What blocks the window

Every statement runs on the interface thread, behind the `Store` interface. Stop (Esc)
takes effect between statements and every 256 rows. One statement that works for a long
time before its first row (a sort, an aggregate, a large write) cannot be interrupted,
and the window does not repaint until it is done. Queries show at most 10,000 rows.

Measured on the development machine with 5,000,000 rows of four columns (245 MB), one
run, g++ Release build:

| Step | Time |
|------|------|
| open and show the first page (counts the rows) | 104 ms |
| jump to the end | under 1 ms |
| sort by an indexed column: first page, last page, middle | 2 ms, 1 ms, 103 ms |
| sort by an unindexed column: first page, last page, middle | 0.4 s, 0.5 s, 3.4 s |
| filter by part of a text (scans the table) | 0.7 s |
| filter by a number in an indexed column | under 1 ms |
| export all rows as CSV (Stop works while it runs) | 11.6 s |
| peak memory of the process | 54 MB |

A page near the end is read backwards from the end, so it costs what the first page
does. A page in the middle costs a walk over half of the rows.

## Limits

- A column whose name holds a double quote is shown without it in query results,
  because Qt removes it. The table view shows the true name.
- Text that is not valid UTF-8 is shown with replacement characters. Editing another
  column of that row leaves it alone. Exporting the table is refused with the row and
  column; exporting a query result writes the replacements. A row whose primary key
  holds such text is read only.
- In CSV, text that reads as a number is quoted and a number is not, so a column
  without a type gets both back. A blob is written `X'00ff'`, and an unquoted field of
  that form is read back as a blob. A new table gets a number type only for a column
  whose every value keeps its spelling (`1.10` stays text).
- An import is refused as a whole when a number column would not keep a spelling such
  as `007`, or a trigger leaves a row out.
- In the cell dialog, changed text with mixed line endings keeps them line by line, so
  a line inserted in the middle shifts which ending a later line gets.
- A WAL database that has a `-wal` file but no `-shm` file gets one on opening.
- A frozen (write-ahead, no log) database that another program starts to write while
  one statement is reading it can give that statement mixed old and new pages.
- One database at a time. No ATTACH browsing (the editor can use ATTACH).

## Layout

| Folder | Holds |
|--------|-------|
| `src/domain` | values, schema, SQL text, filters and paging, pending changes, CSV; no database, no widgets |
| `src/storage` | the `Store` interface, the SQLite implementation, writing edits, CSV files, history |
| `src/ui` | the window, the data and query pages, models, dialogs |
| `test` | domain, storage on real files, the window through its widgets, the large table |

History and the unsent text of the editor are kept in `history.json` in the
application's data folder.
