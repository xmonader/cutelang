# Ledger

A personal finance ledger written in Cute with Qt Widgets.

## What it does

- Accounts with an opening balance, and transactions with date, payee, category,
  amount and note. A transfer moves money between two accounts and counts
  neither as income nor as spending.
- Amounts are whole cents in the `Money` type, read and printed with the locale.
  An amount that could be read two ways, such as `1.5` where `.` groups
  thousands, is refused.
- The transaction table sorts by any column, filters by text, category, account
  and date range, and can be edited in place. Invalid edits are refused with the
  reason in the status bar.
- Every change can be undone and redone (up to 500 steps). Deleting an account
  takes its transactions and recurring rules along, and undo brings them back.
- Budgets per category and month, with the share used.
- A report with income and spending of the last twelve months and the spending
  per category of one month. Hovering a bar shows its figures.
- CSV import with column mapping, preview, a list of bad lines by number, and
  skipping of transactions that are already there. Export of the transactions
  the filter shows.
- Recurring transactions (weekly, monthly, yearly), entered when their date has
  come, at most 1000 per rule at a time.

## Files

The ledger is one JSON file. Without an argument it is `ledger.json` in the
user's data folder. Saving replaces the file in one step (`QSaveFile`) and keeps
the previous version as `ledger.json.bak`. A file that cannot be read is
reported and left untouched. Files of version 1 are read and written back as
version 2.

## What it does not do

One currency, no reconciliation with bank statements, no split transactions, no
encryption, no bank connection. Saving is by hand (Ctrl+S); closing with unsaved
changes asks first. Nothing stops two copies of the program from writing the same
file. Exported text that starts with `=` is written as it is, so a spreadsheet
may treat it as a formula.

## Build, run, test

`make run` in this folder builds the compiler and the program when needed and starts it;
`make run ARGS="home.json"` passes arguments, `make test` runs the tests. The same by hand:

From the root of the Cute repository:

```sh
cargo build --release --offline
cmake -S apps/ledger -B build/ledger -G Ninja -DCMAKE_PREFIX_PATH=$PWD/cmake \
    -DCMAKE_BUILD_TYPE=Release
cmake --build build/ledger
build/ledger/ledger [--quit-after SECONDS] [FILE]
cmake --build build/ledger --target check
```

`LEDGER_SCREENSHOTS=/some/folder` makes the test `pictures_of_the_window` write
PNG files of the main states there.

## With 100,000 transactions

Measured by `test/large_test.cute` in a Release build (g++ 15, Qt 6.10.2,
offscreen, on a shared machine with a load of about 25 on 22 cores):

| Step | Time |
|------|------|
| load the file (22 MB) | 0.4 s |
| open and show the table | 0.7 s |
| filter by text | 0.2 s |
| clear the filter | 1.2 s |
| sort by a column | 0.4 to 1.0 s |
| scrolled frame, slowest of 100 | 8 ms |
| edit, delete or undo one row | under 0.1 s |
| save | 0.6 s |

A build without a build type is not optimized and takes several times as long.

## Layout

| Path | Holds |
|------|-------|
| `src/domain/money.cute` | cents, parsing and printing |
| `src/domain/model.cute`, `ledger.cute` | the data and the ledger with its signals |
| `src/domain/commands.cute`, `history.cute` | changes as commands, undo and redo |
| `src/domain/recurring.cute` | the clock interface and due dates |
| `src/domain/report.cute` | sums for reports and budgets |
| `src/domain/csv.cute`, `importing.cute` | CSV reading, writing, import and export |
| `src/domain/json.cute`, `storage.cute` | the file format, migration, atomic saving |
| `src/domain/session.cute` | one open ledger: data, history, file, clock |
| `src/ui/` | window, pages, dialogs, table model, filter, charts |
| `test/` | domain, storage, window and large-ledger tests |

Only `src/ui` uses widgets. The window reaches the file system through the
`Storage` interface, the date through `Clock`, and message boxes and file dialogs
through `Prompts`, so tests replace them.
