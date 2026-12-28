# Habits

A habit tracker with a focus timer. The rules and storage are in Cute, the window is in QML (Qt Quick Controls).

## What it does

- Habits have a name, a colour and a schedule: every day, chosen weekdays, or a number of times a week (weeks run Monday to Sunday).
- Today can be ticked in the list. Any past day can be ticked in the month calendar, which opens from the habit's row. Later days cannot be ticked.
- Each habit shows its current and longest streak. A scheduled day that was missed ends a run. Today does not end a run until the day is over. Weekdays skip the other days. A times-a-week habit keeps its run while each finished week reached the goal; the current week does not end it early.
- Add, edit, archive (the history is kept) and delete. Ctrl+Z undoes the last 30 changes. The footer offers the undo of the last change.
- Focus timer: a work length and a break length, with pause, resume and reset. Each finished work phase adds one session to the chosen habit. The timer reads the clock every 250 ms and computes what is left, so a late tick or a sleeping computer does not lose time. A work phase that ended during sleep counts as done. The timer then stops after the break, and it does not count more than one session per run.
- Statistics: the completion of the active habits for each of the last 12 weeks, drawn as bars, and one line per habit with its streaks and focus sessions.
- Light and dark theme, from the View menu or with Ctrl+T. The choice is stored.
- Keyboard: Ctrl+N new habit, Ctrl+Z undo, Ctrl+Q quit, Space ticks today in the list, Enter edits the selected habit.
- Storage: one JSON file. Each change is written through `QSaveFile`, so the file is replaced in one step or not at all. The theme is kept next to it, in `habits.json.ini`.

## Where the data is

The default file is `habits.json` in the application data folder that Qt chooses. Start the program with `--file PATH` to use another file.

If the file cannot be parsed or has values that do not fit the format, it is renamed to `habits.json.damaged-YYYYMMDD-HHMMSS` (with a counter if that name is taken). The list then starts empty, and the footer shows both paths. If the file cannot be read at all, saving is refused, so that the program never writes over a file it did not understand.

File format, version 1:

```
{ "format": 1, "habits": [ { "id": 1, "name": "Read", "colour": "#3366cc",
    "schedule": { "kind": "every" | "weekdays" | "per_week", "value": 0 },
    "created": "2026-12-01", "archived": false, "focusSessions": 0,
    "ticks": ["2026-12-27"] } ] }
```

For `weekdays` the value is a bit mask: bit 0 is Monday, bit 6 is Sunday. For `per_week` it is the goal from 1 to 7.

## Build, run and test

`make run` in this folder builds the compiler and the program when needed and starts it;
`make run ARGS="--file habits.json"` passes arguments, `make test` runs the tests. The same by hand:

The compiler is built once in the repository root with `cargo build --release --offline`. Then, from the repository root:

```
cmake -S apps/habits -B build/habits -G Ninja -DCMAKE_PREFIX_PATH=$PWD/cmake
cmake --build build/habits
QT_QPA_PLATFORM=offscreen ctest --test-dir build/habits
./build/habits/habits [--file PATH]
```

## Layout

- `domain.cute`: schedules, streaks, weekly completion, form checks and the text of a schedule. It has no clock, no storage and no widgets.
- `focus.cute`: the focus timer as a state machine. Every answer comes from the clock reading that the caller passes in.
- `clock.cute`: the `Clock` interface and `SystemClock`.
- `store.cute`: the `HabitStore` interface, `JsonFileStore`, the JSON format and the handling of damaged files.
- `controller.cute`: `HabitController`, the list model that QML reads, every change with its undo entry, and the timer calls. The store and the clock come in through the constructor.
- `main.cute`: the start-up. It chooses the file, builds the objects and shows the window.
- `Main.qml`, `HabitsPage.qml`, `HabitForm.qml`, `HabitCalendar.qml`, `FocusPage.qml`, `StatsPage.qml`: the window and its pages. `Theme.qml` and `Roles.qml` are singletons: the colours and the role numbers of the list.
- `prefs.cute`: the `Preferences` interface and its file, for the theme.
- `test/`: `domain_test.cute`, `store_test.cute`, `controller_test.cute`, `focus_test.cute` and `window_test.cute`; `fakes.cute` holds the clock, store and preferences they share.

## Tests and their limits

The tests use `cute_add_test`. The domain and timer tests use fixed dates and milliseconds. The storage tests write real files in `Test.tempDir()`. The controller tests set the date with a `ManualClock`, keep the file in a `MemoryStore`, and call the same methods that QML calls.

`window_test.cute` loads `Main.qml` with a controller built from the fakes and drives it with clicks and keys: adding, ticking, undo, a day in the calendar, a change of date while the window is open, the timer, a damaged file and the question before quitting. Offscreen tests do not cover how a desktop draws the window or moves the focus.

## Known limits

- The date is checked once a second and when the window becomes active, so "Done today" and the streaks change at most a second after midnight.
- Archived habits are left out of the completion bars. They still appear in the list and in the per-habit lines.
- Closing the window asks first when a focus session runs or when the last save failed.
- A running focus session is not saved. Quitting loses it, as the dialog says.
