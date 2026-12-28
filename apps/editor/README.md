# Editor

A tabbed text editor for notes and source files, written in Cute with Qt Widgets.

## What it does

- Tabs: new, open, save, save as, reorder, close. Closing a changed tab or the
  window asks to save, discard or cancel. Cancel on any of them keeps them all.
- Line numbers and a mark on the current line.
- Find and replace with match case, whole word and regular expression. Replace
  all is one undo step. An invalid expression is explained with its position.
- Find in all files of a folder. It runs in short slices, can be stopped, and a
  click on a result opens the file at the line.
- Syntax colours for Markdown, JSON and Cute.
- Recent files, go to line, line and word count.
- Notices a file that another program changed or removed.
- Reopens the tabs and cursor positions of the last session.
- Keeps a copy of unsaved text every two seconds and offers it after a crash.
- Settings (font, tab width, wrap, light or dark) apply at once and are stored.

Files must be UTF-8 and at most 16 MiB. Binary files are refused. A byte order
mark, the line endings and the final newline are written back as they were. In
a file that mixes endings, unchanged lines keep theirs and new lines get the
most common one.

## Limits

- One encoding, UTF-8.
- Find in files reads the files on disk, not unsaved text in open tabs. It skips
  `.git`, `node_modules`, links to folders, binary files and files over 4 MiB,
  and lists at most 5000 matching lines.
- Lines over 20000 characters are not coloured.
- A second copy of the editor using the same state folder does not restore or
  keep tabs and recovery copies.

## Build, run, test

`make run` in this folder builds the compiler and the program when needed and starts it;
`make run ARGS="notes.txt"` passes arguments, `make test` runs the tests. The same by hand:

From the repository root, after `cargo build --release`:

```sh
cmake -S apps/editor -B build/editor -G Ninja -DCMAKE_PREFIX_PATH=$PWD/cmake
cmake --build build/editor -j4
build/editor/cute-editor [--state folder] [file...]
cmake --build build/editor --target check -j4
```

`--state` names the folder for settings, session and recovery copies. Without it
they are in the application data folder (`~/.local/share/cute-editor`). The
tests use QCoro, which CMake downloads unless
`-DFETCHCONTENT_SOURCE_DIR_QCORO=<folder>` points at a copy.

## Layout

| Path | Contents |
|------|----------|
| `domain/` | No widgets: bytes and line endings, search, highlighting rules, the file system interface, documents, folder search |
| `store/` | Settings, session, recent files and recovery copies as JSON files |
| `ui/` | Editor widget, window, find bar, find in files panel, settings, dialogs behind the `Prompts` interface |
| `test/` | Domain tests, storage tests with real files, flows through the real window |

To add a language to the highlighting, write a function in `domain/syntax.cute`
that returns a `Language` and add it to `languages()`.
