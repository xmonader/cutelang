# Tracker

Plan and follow work on projects, alone or in a small team that shares a server.
A project holds tasks with a title, notes, a state (to do, doing, review, done),
a priority, a due date, labels, an estimate in hours and the tasks it waits for.

## Build, run and test

```sh
make run                                  # build and start the window
make run ARGS="--data /path/to/projects"  # projects in another folder
make run-server DATA=/path/to/projects    # tracker-server on 127.0.0.1:8713
make run ARGS="--server http://127.0.0.1:8713"
make test                                 # the drag tests need xvfb-run and xdotool
make clean
```

The build folder is `build/apps/tracker` in the repository. Without the Makefile:

```sh
cmake -S . -B build -G Ninja -DCMAKE_PREFIX_PATH=<repository>/cmake
cmake --build build && cmake --build build --target check
```

`-DTRACKER_LIBRARY_TYPE=SHARED` builds the modules as shared libraries.

## Using it

The project list is on the left, the tasks are in the middle as a table or a
board, and the form of the selected task is on the right.

| Key | Action |
|-----|--------|
| Ctrl+Shift+N | new project |
| Ctrl+N | type a new task |
| Ctrl+Return | apply the form |
| Ctrl+S | save |
| Ctrl+Z, Ctrl+Shift+Z | undo, redo (`Edit > Undo back to` lists the steps) |
| Ctrl+Delete | delete the selected tasks |
| Ctrl+Left, Ctrl+Right | move the selected tasks to the previous or next state |
| Ctrl+F | search |
| Ctrl+1, Ctrl+2 | table, board |
| Ctrl+D | dashboard |
| Ctrl+I, Ctrl+E | import a project file, export as project file or CSV |
| F5 | read the list of projects again |

Cards on the board can also be dragged to another column.

The search field takes these terms, all of which must hold. `-` in front turns a
term round.

```
word  "two words"                      in the title or the notes
state:todo|doing|review|done|open
priority:high  priority>=high
label:bug  label:none
due:today  due:none  due:overdue  due<7d  due>2w  due<=2026-05-01
estimate>8
is:blocked  is:ready  is:overdue
#12
```

## Where the projects are

Either a folder with one JSON file per project, or a `tracker-server`, chosen in
`Project > Settings`. The settings are in `tracker.ini` in the data folder of
your account, or in the file given with `--settings`.

Each stored project has a version number. A save names the version it replaces,
so when somebody else saved first you are asked: keep yours, or take theirs.
There is no merge of the two.

A file that cannot be read is named with the reason and is never overwritten.
Files are written with `QSaveFile`. Deleting a project leaves a small
`<id>.json.deleted` file with its last version, so that a new project with the
same name is not taken for the old one.

`tracker-server` listens on 127.0.0.1 only. It has no login and no encryption;
do not put it behind a forwarder that opens it to a network.

## Limits

- Saving is by hand (Ctrl+S). The title shows `*` when there are unsaved
  changes, and closing asks.
- Undo keeps the last 200 steps of the project that is open. Opening another one
  forgets them. The written history of a project keeps 500 entries.
- A document over 16 MB is refused. The client reads a whole answer before it
  checks the size.
- With files in a folder, reading and writing happen in the window's thread.
  Only the server is asked without blocking.
- A lost answer to a save is repeated safely. A lost answer to a delete is too.
- The list of projects is not watched; press F5 to see what others added.

## Layout

| Folder | Module | What is in it |
|--------|--------|----------------|
| `models` | `Models` | tasks, dependencies, changes and undo, the search language, statistics. No widgets, files or network |
| `storage` | `Storage` | the `ProjectStore` interface, the JSON format, the folder and the HTTP client |
| `server` | `Server` | the HTTP interface, and `tracker-server` |
| `dashboard` | `Dashboard` | the statistics view in QML |
| `app` | the program | the window, its parts, and `workspace.cute` with what it does to projects |
| `test` | | one file for each part; `fakes.cute`, `appfakes.cute` and `netfakes.cute` are shared helpers |
