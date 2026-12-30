## Current State (2026-12-30)
Milestones M0 to M7 of docs/PLAN.md are implemented on `master`. `make verify` is the
full check: unit, golden and diagnostics tests, LSP session, bindings comparison, all
examples and tests/run under GCC, Clang and `--checked`, and a gdb session.

Four review rounds ran, the last one with QML; fixes have tests in tests/run, tests/qml, tests/fail.
References to all objects are checked at run time; remaining holes are listed in docs/DESIGN.md.
Now: milestone 2, docs/MILESTONE-2.md with designs in docs/design/. All phases A to F are merged (checked and owned
collections, function values, test framework, generic functions, interfaces, modules). Phase G, proof by real apps: `apps/editor`,
`feeds`, `habits`, `ledger`, `tracker` (in modules), `gitview`, `diagram`, `sqlview`, `logview` and `httpclient` are done, `make run` and `make test` in each. The defects the
tracker found are fixed. Struct methods that can reach what holds them work on a copy (`lower/places.rs`). `background` jobs are done
(docs/design/background.md; a job walks a directory with `QDir.entryInfoList`). The compiler findings of the
last four apps are fixed, and generated code no longer copies lists and strings when it only reads them.
Classes over Qt classes that are not QObjects (graphics, list, tree, table and standard items, undo commands) are done:
docs/design/plain-qt-objects.md, with the differences at its end. `make leaks` runs the leak check.
`make install` (docs/INSTALL.md, `make test-install`), MIT license, docs/TUTORIAL.md and docs/GUIDE.md are done; `make docs-test`
runs docs/samples and compares them with both documents. A binding may read through `owned let` fields.
Qt modules: Core, Gui, Widgets, Network, Qml, Quick, Sql, Svg, SvgWidgets, PrintSupport, Xml,
QuickControls2, QuickWidgets, UiTools, DBus, OpenGL, OpenGLWidgets and Help. All but Core may be
missing: `cute-bindgen` and `tests/run` (a `modules` file per program) then say what they leave out.
`cute-bindgen --report` lists what has no binding. Multimedia, Charts, WebSockets, SerialPort and
PDF development files were not installed, so they have no bindings.
The memory holes that a contained change could close are closed; DESIGN.md says why each other one stays.
Closure cycles through another name are compile errors, and `--checked` builds name leaked instances.
The limits those apps met are fixed, or listed in DESIGN.md. The sender of a Qt signal is deleted only after its handlers (`cute::Sending`).
Repository: github.com/xmonader/cutelang (public, 2026-12-30). Website: `site/` (`make site`, `make site-check`, `make site-serve`),
published to xmonader.github.io/cutelang by `.github/workflows/site.yml` on a push to master that changes `site/`.
Every Cute program on the site is compiled by `site/check.py`; run it after a change of the language or of a message.
Next: a literal too large for a sized integer is cut silently (`let b: UInt8 = 300`); a repeated `match` arm is accepted; a wrong
`owned var list: [owned T]` adds a second error that shows `<error>`. Then an install test on a clean machine and checks on GitHub.
An object used by one statement only is deleted at the end of that statement (`temporaries` in lower.rs).
Known gaps: an override in an unknown importer, or one Qt calls from inside another of its methods, is not checked for deletion.
Items that Qt created are watched against the object that lent them (`@lends` in bindings overrides); limits in DESIGN.md.
Run programs with `ulimit -c 0`: crash dumps hold the environment and must never be committed.

## Map
- `crates/cutec/src`: `lexer`, `parser`, `ast`, `symbols` (declarations and .qapi),
  `lower` (type check + lowering of bodies), `borrow` (owners and moves per path), `emit` (classes, trees, `#line`), `fmt`,
  `lsp`, `golden` (tests).
- `crates/cute-bindgen/src`: `clang` (libclang wrapper), `extract`, `overrides`, `render`.
- `bindings/qt6`: `Cute.qapi` and `QtCoreExtra.qapi` are hand-written, `Qt*.qapi` are generated, `overrides/` holds
  ownership rules.
- `scripts/run_examples.sh` honours CUTE_CXX, CUTE_CHECKED, CUTE_SANITIZE, CUTE_JOBS.

## Key Decisions
- docs/PLAN.md "Decisions taken". Syntax is Qt-native, not Vala-like (user, 2026-12-18).
- One pass checks and lowers; statements go to a buffer so `?`, `await`, `match` work as values.
- Operands with side effects are stored in order, because C++ leaves the order open.
- All files of one `cutec` call form one module.
- An override rule that matches nothing is an error. Trailing parameters that Cute cannot
  spell are dropped when they have defaults.

- A borrow records its owners and how many scopes are open where they live. Values are checked
  where they are stored: `let`, assignment, containers, block results, `return`.
- Fields that `init` must set are tracked as hidden variables of the same flow analysis.
- Every connection of an object goes through its `cute_links` member, destroyed first.
- All object references are checked at run time; only lists and generics rely on prediction.
- A field cannot hold a list of borrowed objects; `[owned T]` and `[child T]` (and the map forms) are
  in `runtime/cute/collections.h` and `lower/owned.rs`.

## Environment Notes
- Qt 6.10.2. `moc` on PATH is Qt 5; Qt 6 moc is /usr/lib/qt6/libexec/moc.
- libclang 21 at /usr/lib/llvm-21/lib/libclang.so.
- QCoro is downloaded (v0.13.0, pinned commit) unless `find_package(QCoro6)` finds one.
