## Current State (2026-12-27)
Milestones M0 to M7 of docs/PLAN.md are implemented on `master`. `make verify` is the
full check: unit, golden and diagnostics tests, LSP session, bindings comparison, all
examples and tests/run under GCC, Clang and `--checked`, and a gdb session.

Four review rounds ran, the last one with QML; fixes have tests in tests/run, tests/qml, tests/fail.
References to all objects are checked at run time; remaining holes are listed in docs/DESIGN.md.
Now: milestone 2, docs/MILESTONE-2.md with designs in docs/design/. Phases A (checked collections), B (function values) and C (test framework) are merged; D (generic functions and interfaces) and E (owned collections) are merged; F (modules) is in progress, then five real apps as proof (phase G).
Items that Qt created are watched against the object that lent them (`@lends` in bindings overrides); limits in DESIGN.md.
The crash dumps with credentials were purged from history on 2026-12-27 (commit ids changed). Run programs with `ulimit -c 0`; dumps hold the environment.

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
