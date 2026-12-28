# Feeds

A reader for RSS 2.0, RSS 1.0 and Atom feeds with a download queue for their
attached files, written in Cute with Qt Widgets and Qt Network.

## What it does

- Subscribe by address. Feeds are kept in folders, which can be nested
  (`News/Linux`). An address that answers with something other than a feed is
  refused with the reason.
- Refresh with at most four requests at a time, a 30 s transfer timeout, at most
  five redirects (permanent ones change the stored address), `ETag` and
  `If-Modified-Since`, and up to three attempts with growing waits for temporary
  errors (timeouts, cut connections, 408, 425, 429, 500, 502, 503, 504).
  A timer refreshes every 30 minutes; Preferences changes that.
- Article list with unread and starred markers, unread counts in the tree,
  search over title, author and text, mark read, mark all read.
- The reading pane loads nothing from the network. Images are replaced by their
  description; links open in the web browser when clicked.
- Downloads go to `<name>.part` and are renamed when complete. They can be
  paused and resumed by HTTP range. A server that ignores the range, or a file
  that changed, makes the download start from zero. Closing the window stops
  transfers and the next start continues them.
- OPML import and export.
- Data is kept as JSON files, each replaced atomically. A damaged file is moved
  to `<name>.damaged` and reported.

## What it does not do

- No sign-in for feeds, no proxy settings, no certificate exceptions.
- A failed download waits for Resume; it is not retried by itself.
- Images in articles are never shown.
- Unread rows are marked with a dot, not bold type (see "Limits of Cute").
- Encodings other than UTF-8, UTF-16, Latin-1 and Windows-1252 are read as
  UTF-8.
- Redirects of downloads are followed by Qt; only feed redirects are counted and
  checked by the program.

## Build, run, test

`make run` in this folder builds the compiler and the program when needed and starts it;
`make run ARGS="--data /some/dir"` passes arguments, `make test` runs the tests. The same by hand:

From the repository root, with the compiler built (`cargo build --release`):

```sh
cmake -S apps/feeds -B build/feeds -G Ninja -DCMAKE_PREFIX_PATH=$PWD/cmake
cmake --build build/feeds
build/feeds/feeds                    # data in the usual application folder
build/feeds/feeds --data /some/dir   # or in a folder of your choice
# --quit-after 3000 closes the window after three seconds, for scripted runs
cmake --build build/feeds --target check
```

The tests contact only a server they start on 127.0.0.1. To get pictures of the
window, create a folder `shots` and run the window test from its parent:
`build/feeds/feeds.window_test screenshots`.

Keys: Ctrl+N add a feed, F5 refresh all, Esc stop, Ctrl+D star, Ctrl+M read or
unread, Ctrl+L download the attached file, Ctrl+F search.

## Layout

| File | Holds |
|---|---|
| `src/model.cute` | articles, feeds, folders, merging, search, counts |
| `src/dates.cute` | tolerant feed dates |
| `src/xmltext.cute` | tag names and attributes, entity repair |
| `src/feedparser.cute` | RSS and Atom, document encodings |
| `src/opml.cute` | subscription import and export |
| `src/storage.cute` | `interface Storage` and the JSON files |
| `src/http.cute` | `interface Http` and the network client |
| `src/refresher.cute` | the refresh queue, retries, the timer |
| `src/downloads.cute` | the download queue |
| `src/session.cute` | the application without widgets |
| `src/feedtree.cute`, `articleview.cute`, `downloadpanel.cute`, `settingsdialog.cute`, `mainwindow.cute` | the window |
| `test/server.cute` | the misbehaving HTTP server used by two test files |

## Limits of Cute that shaped the code

- Interfaces cannot have `async` methods. `Http.get` returns a `Fetch` object and
  the caller awaits its `done` signal.
- `QXmlStreamReader.name()`, `text()` and `attributes().value()` are not bound
  (they return `QStringView`). Tags are read from the source text in front of
  `characterOffset()`.
- There is no `QVariant` of a `QFont`, so a model cannot make rows bold.
- `sleep` cannot be cancelled, so the wait between retries is an object with a
  signal.
