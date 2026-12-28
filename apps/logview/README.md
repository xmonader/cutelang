# logview

A viewer for large log files, written in Cute with Qt Widgets. It reads a file
in background jobs and keeps only the lines on screen in memory. It never
writes to the log.

## What it does

- Opens a file at once and shows its first lines while the rest is indexed.
  The status line shows how far the index is.
- Follows a file that grows. A file that is cut short, replaced or rotated is
  read again, and the status line says so. A file that disappears keeps its
  lines on screen until it returns.
- Searches for a text or a regular expression. Matches arrive while the search
  runs. F3 and Shift+F3 go to the next and previous one, Esc stops.
- Filters by level, time range and text into a second view below. A click there
  goes to the line in the main view. A line with neither a level nor a time,
  such as a line of a stack trace, counts as part of the line above.
- Exports every line that the filter finds, whole and unchanged.
- Recognises ISO times with levels, syslog (RFC 3164 and 5424), JSON lines and
  web server access logs, and colours lines by level.
- Shows a histogram of lines per minute with the errors in red. A click goes to
  that time.
- Bookmarks, go to line, go to time, copy, wrap, tabs, recent files.

## Keys

| Key | Does |
|-----|------|
| Ctrl+O, Ctrl+W, Ctrl+Q | open, close the tab, quit |
| F5 | read the file again |
| Ctrl+F, F3, Shift+F3, Esc | search, next, previous, stop |
| Ctrl+L, Ctrl+T | go to a line, go to a time |
| Ctrl+B, F2, Shift+F2 | bookmark, next, previous |
| Ctrl+C | copy the selected lines |
| Ctrl+E | export the filtered lines |
| Ctrl+Shift+F, Ctrl+Shift+W | follow the end, wrap |
| Arrows, Page Up and Down, Home, End | move; with Shift, select |

A time is written as `12:30`, `12:30:05`, `03-01 12:30` or
`2024-03-01 12:30`. What is left out is taken from the first line with a time.

## Build, run and test

From this folder, with the repository's compiler:

```sh
make                       # builds into ../../build/apps/logview
make run ARGS="app.log"
make test
```

Or without make:

```sh
cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=<repository>/cmake
cmake --build build
cmake --build build --target check
```

`logview --quit-after=3000 app.log` closes itself after three seconds, for a
script that runs the whole program.

Recent files and bookmarks are kept in `settings.json` in Qt's configuration
folder, or in the file that `LOGVIEW_SETTINGS` names.

## Layout

| File | Holds |
|------|-------|
| `src/domain/format.cute` | times and levels of a line |
| `src/domain/reader.cute` | lines of a file with bounded memory |
| `src/domain/marks.cute` | where some lines start |
| `src/domain/indexing.cute` | the index job |
| `src/domain/query.cute` | what a search or filter asks for |
| `src/domain/scanning.cute` | search, filter, export and go to time jobs |
| `src/domain/paging.cute` | the jobs that read what is shown or copied |
| `src/domain/follow.cute` | whether a file grew or was replaced |
| `src/domain/document.cute` | one open log |
| `src/domain/scan.cute` | one search or filter and its results |
| `src/storage/settings.cute` | recent files and bookmarks |
| `src/ui/` | the virtual view, histogram, tab, window, dialogs |
| `test/` | tests of formats, jobs, following, storage and the window |

The window and its tests get the settings store and the dialogs as interfaces,
so the tests use fakes.

## Limits

- A line is shown up to 4 KiB and ends with `[...]` when it is longer. Copy
  takes up to 64 KiB of a line and 8 MiB in all. Export writes lines whole.
- A regular expression looks at the first 64 KiB of a line. A text search looks
  at all of it.
- Each match of an expression may take 100,000 steps of the regex engine. A
  line that needs more counts as not matching and is reported; after 200 such
  lines the search stops with a message. This is what bounds `(a+)+$`.
- Without "Match case", a text of ASCII letters matches ASCII letters of either
  case. A text with other letters is compared as Unicode text, line by line,
  which is slower.
- A search or filter keeps 2,000,000 lines. An export has all of them.
- Times without an offset are taken as written. Syslog times have no year and
  get the year in which the file was last changed, so a file that runs from
  December into January is out of order.
- In JSON lines the first `level` and `time` keys count, also in a nested
  object.
- A change of a file is noticed within half a second by its size, the time it
  was made, and its first and last 256 bytes. A change that keeps all of these
  is not noticed.
- Bookmarks are line numbers. They are dropped when a change is noticed while
  the file is open, but not when it changed while the program was closed.
- A line without a line break that is being appended to is read from its start
  each time, which matters only for lines of many megabytes.
- The window reads no log content itself. On its own thread it does look
  whether a file exists and can be opened when you open it, and it writes the
  settings file. On a network file system that does not answer, those two can
  hold the window.
- The file dialog is Qt's.
