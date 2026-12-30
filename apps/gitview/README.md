# Gitview

A git client with a window. It runs the `git` program (2.26 or newer) and
shows what it says.

## Build, run and test

```sh
make run                          # build and start the window
make run ARGS=/path/to/folder     # open a repository at once
make test
make clean
```

The build folder is `build/apps/gitview` in the repository. Without the
Makefile:

```sh
cmake -S . -B build -G Ninja -DCMAKE_PREFIX_PATH=<repository>/cmake
cmake --build build && cmake --build build --target check
```

The program takes `gitview [--quit-after SECONDS] [FOLDER]`.

The tests make their own repositories in temporary folders, with the global and
system settings of git switched off. Push, pull and fetch go to a bare
repository in a folder.

## What it does

- History with a graph, branch and tag names, loaded while git writes it.
  Search by message, author or path.
- A commit with its message, files and diff, unified or side by side. A merge
  is compared with its first parent.
- The working tree: staged and unstaged files; stage, unstage and discard by
  file, by hunk and by line; commit and amend.
- Branches (create, switch, rename, delete), check out a remote branch or a
  commit, stash (push, apply, pop, drop), fetch, pull, push, abort a merge.
- Force push (Remote menu): the question names the branch, the remote and how
  many commits the remote loses. Git is given the commit the branch was at
  there when last fetched (`--force-with-lease`), so the push is refused when
  someone else has pushed since.
- A rebase, cherry-pick, revert or `git am` that stopped is named under the
  window, and can be continued or aborted (Branch menu). Continuing commits
  with the message git proposes.
- Blame of a file, from the changes or from a commit (right click a file).

| Key | Action |
|-----|--------|
| Ctrl+O, F5 | open a repository, read it again |
| Ctrl+1, Ctrl+2 | history, changes |
| Ctrl+F | search the history |
| Ctrl+S, Ctrl+U | stage, unstage the chosen files |
| Shift+arrows, Shift+click | select lines of the diff |
| S, U | stage, unstage the chosen lines, or the hunk under the cursor |
| Space, Ctrl+click | in the diff: add or remove one line of the choice |
| Escape | in the diff: clear the choice |
| Ctrl+D | diff side by side |
| Ctrl+Return | commit |
| Ctrl+B | new branch |
| Ctrl+Shift+F, L, P | fetch, pull, push |
| Ctrl+Shift+B | blame the chosen file of a commit |
| Esc | stop the running change |

## Choosing lines

Drag over lines of the diff, or select them with Shift and the arrow keys or a
click. Every added or removed line that the selection touches counts, as a
whole, and is tinted over its width. The buttons then say how many: "Stage 3
lines". Without such a line in the selection they act on the hunk under the
cursor. Side by side, a selection is on one side only: the left chooses removed
lines, the right added ones.

Lines that do not follow each other are chosen one by one: Ctrl+click on a
line, or Space with the cursor on it, adds or removes it, in both views and on
both sides. What is selected at that moment joins the choice. A click without
Ctrl or Escape clears it.

Removed lines followed by added lines are taken as pairs: the first added line
stands for the first removed one, and so on. So of two neighbouring changed
lines, choosing the removed and the added line of the first stages that change
alone, in its place.

The lines that are not chosen stay as they are where the change goes. So
staging only the added line of a changed line keeps the old line in the index
and adds the new one after it. A line that had no line end gets one when a line
now follows it. This works for changed, new, deleted and renamed files, not for
links, submodules, binary files or a diff that was cut off. The diff shows a
file as git would store it, after line end conversion and clean filters, and
that is what is staged. Discarding lines of a converted file writes the whole
file back through the same conversion.

Before the change is made the diff is read again. If it is not the one that was
shown, because the file or the index changed, nothing is done and a message
says so. Git would otherwise look for the lines elsewhere in the file.

Everything that loses work asks first, says what is lost, and has Cancel as the
default. What was asked about is checked again before it is done: a file that
was written while the question was open is not discarded, a branch that got new
commits is not deleted, a stash whose number moved is not dropped, and a commit
is refused when the index or the last commit is not the one that was shown.

Ignored and untracked files are not overwritten: a switch refuses, and so do a
pull and a discard that would have to write where such a file is. Pull is a
fetch of the branch's remote followed by a merge of its upstream, because
`git pull` cannot be told to leave ignored files alone.

One change runs at a time. Closing while one runs, or with a typed commit
message, asks.

## What git still runs

Opening a folder reads it. For reading, the program passes `--no-ext-diff`,
`--no-textconv`, `-c core.fsmonitor=false` and `-c log.showSignature=false`,
and allows no protocol (`GIT_ALLOW_PROTOCOL` empty), so that reading contacts
nothing and runs no `core.sshCommand`. The price: in a partial clone, a diff
that needs a missing object shows git's error instead of fetching it.

That does not make a folder from a stranger safe. These still run when the
folder's `.git/config` or `.git/hooks` asks for them. A clone does not bring
either; a folder that was copied or unpacked from somewhere does.

- Clean, smudge and process filters named in `.gitattributes`: already when the
  status or a diff is read, and again when lines or hunks are discarded.
- Hooks: on continuing a stopped operation, on commit (`pre-commit`, `prepare-commit-msg`, `commit-msg`,
  `post-commit`), push (`pre-push`), switch, merge and pull, and others.
- On fetch, pull and push: `core.sshCommand`, credential helpers, remote
  helpers. On a merge: merge drivers. On a signed commit: the gpg program.

Git never asks for a password here: `GIT_TERMINAL_PROMPT=0`, and it runs in its
own session so ssh has no terminal. Use a key in an agent or a credential
helper.

## Limits

- File names that are not UTF-8 are listed, diffed, staged, unstaged and
  discarded. They cannot be blamed, and a new one cannot be previewed, because
  Qt passes process arguments as text.
- A change of the file mode is staged only with the whole file.
- A rebase cannot be started here, only continued or aborted, and a commit of
  it cannot be skipped.
- Force push replaces the branch the current one follows, no other.
- A change made outside is noticed when git's folder changes. An edit of a
  file in the working tree is seen when the window gets the focus or on F5.
- Cancel and closing end `git`. A program that a hook or ssh started may go on.
  Ending gitview from a terminal (Ctrl+C) leaves a running git to finish.
- A diff is cut at 2 MB or 20,000 lines, a blame at 8 MB.
- Reading is given up after two minutes. Changes have no time limit.

## Layout

| Folder | What is in it |
|--------|---------------|
| `src/domain` | parsers for git's machine formats, the graph, hunk patches. No processes, no widgets |
| `src/git` | the `GitRunner` interface and the QProcess runner, the command lines, the operations of a `Repository` |
| `src/app` | `Session`: the open repository, the one running change, late answers, watching |
| `src/ui` | the window and its parts |
| `test` | parsers on recorded output; operations on real repositories; the session; the window through its widgets and dialogs |

## Size and speed

Measured with a Release build on a repository of 50,000 commits (made with
`git fast-import`, at most two graph columns), offscreen, three runs:

| | |
|---|---|
| first rows on screen | 0.20 to 0.34 s after opening |
| all 50,000 rows | 0.55 to 0.98 s |
| longest the event loop waited while loading | 8 to 12 ms |
| jump to another part and repaint | 1.4 ms on average, 4 ms at worst |
| resident memory | 48 MB before opening, 89 MB after |
| search by message | 0.22 to 0.24 s |
