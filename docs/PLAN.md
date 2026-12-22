# Cute implementation plan

Companion to `DESIGN.md` (what the language is) and `SYNTAX.md` (the rules).
The programs in `examples/` are the acceptance tests: a milestone is done when
its examples build and match `expected.txt`, and every earlier example still
does.

Status (2026-12-22): M0 to M7 are done. `make verify` runs every check named
below.

| Milestone | Where its check lives |
|-----------|-----------------------|
| M0 to M2, M5, M6 | `scripts/run_examples.sh` on `examples/`, `tests/run/`, `tests/cmake/` |
| M3 | `scripts/test.sh` on `examples/fail/`, `tests/fail/`, `tests/check/` |
| M4 | the same examples, and `scripts/check_bindings.sh` |
| M7 | `scripts/test_debug.sh` (gdb), `scripts/test_lsp.py`, `make variants` (`--checked`, Clang), `formatting_changes_nothing` in `crates/cutec/src/golden.rs` |

## Decisions taken

| Decision | Choice | Needed by |
|----------|--------|-----------|
| Compiler language | Rust (one workspace: `cutec`, `cute-bindgen`) | M0 |
| Output | `.h`/`.cpp` per `.cute` file; real Qt 6 moc via AUTOMOC | M0 |
| Baseline | Qt 6.5+, C++20, CMake 3.21+ | M0 |
| `Int` width | 64-bit, implicit conversion at Qt `int` boundaries | M1 |
| Ownership mistakes | compile errors (strict) | M3 |
| UI construction | `tree` blocks with bindings | M2 |
| Async runtime | QCoro | M6 |
| PySide typesystem data | reference only, nothing copied | M4 |

## Test layers

Layers 1 to 3 run from `make test`; `make examples` and `make variants` run the
other two.

1. Lexer and parser: `tests/parse/*.cute` with a golden AST dump (`.ast`).
2. Checker: `examples/fail/*.cute` must fail with the annotated diagnostic;
   every `examples/*/` program must pass the checker.
3. Emitter: `tests/emit/*.cute` with golden `.h`/`.cpp`. Goldens are reviewed
   by hand when they change, never regenerated blindly
   (`CUTE_BLESS=1 cargo test` writes them).
4. C++ hygiene: generated code for every example compiles with
   `-Wall -Wextra -Werror` under GCC 15 and Clang 21.
5. End to end: `make examples` builds and runs each example (see
   `examples/README.md`).

`make verify` runs all of them and `make check-bindings`.

## M0: pipeline skeleton

Goal: `examples/01-hello` builds through CMake and prints its line.

- Makefile with `build`, `test`, `lint` (`cargo clippy -D warnings`,
  `cargo fmt --check`), `examples`, `verify`, `clean`.
- Cargo workspace, `crates/cutec` with a CLI:
  `cutec compile <in.cute>... --out-dir <dir>` and `cutec check <in.cute>...`.
- Lexer (full token set from SYNTAX.md, so later milestones only touch the
  parser) and a parser for `fn`, calls, string literals.
- Diagnostics with file, line, column and a source excerpt.
- Emitter for free functions and `print` (lowered to a `cute::print` helper
  in `runtime/cute/io.h` writing through `QTextStream(stdout)`).
- `cmake/CuteConfig.cmake` with `cute_target_sources(target files...)`: a
  custom command per file running `cutec compile`, generated files added to
  the target, `runtime/` added to its include path.
- `examples` runner script.

Check: `make examples` prints `01-hello ok`.

## M1: core language

Goal: `02-basics`, `03-wordcount`.

- Parser: everything in SYNTAX.md except `object`, `tree`, `on`, `async`.
- Name resolution with modules and `import`.
- Type checker: inference for `let`, `T?` flow typing (`if let`, `??`, `?.`),
  enums with payloads, exhaustive `match`, closures, ranges.
- Lowering: structs to C++ structs, enums to `std::variant`, `match` to
  `std::visit` or a switch, interpolation to `QString::arg`, closures to
  lambdas, `[T]`/`[K: V]` to `QList`/`QHash`, `map`/`filter`/`sorted` to
  inline loops.
- Hand-written `bindings/qt6/QtCore.qapi` subset: `QString`, `QStringList`,
  `QList`, `QHash`, `QSet`, `QFile`, `QIODevice`, `QDir`, `QUrl`.
- `.qapi` parser (same front end as `.cute`, `extern` declarations only).

Check: both examples ok; parse and emit goldens for each construct.

## M2: objects, ownership at runtime, trees

Goal: `04-signals`, `05-ownership`, `06-counter`.

Order inside the milestone, each step committed separately:

1. `object` with `prop`, `signal`, plain fields, `init`, `deinit`, methods.
   Emits `Q_OBJECT`, `Q_PROPERTY`, getters, setters with equality check,
   change signals.
2. `on` handlers in objects and free functions, `in ctx`, `connect` with the
   right context object. Example 04 passes.
3. Ownership lowering: `owned` to `std::unique_ptr`, `weak` to `QPointer`,
   `parent:` construction, `@transfer` releasing the `unique_ptr`, scope-end
   destruction order. Example 05 passes. (The checks come in M3; here only
   the lowering.)
4. Construction with property arguments (`Node(name: "a")`).
5. Hand-written `QtWidgets.qapi` subset: `QApplication`, `QWidget`,
   `QLabel`, `QPushButton`, `QAbstractButton`, `QVBoxLayout`, `QBoxLayout`,
   `QLayout`.
6. `tree` blocks: attach rules, `as name` children, handlers on children.
7. Bindings: dependency extraction, one `cute_eval_*` method per binding,
   connections to each dependency's notify signal. Example 06 passes.

Check: examples 01 to 06 ok; generated headers go through Qt 6 moc
(`/usr/lib/qt6/libexec/moc`, never the Qt 5 one on `PATH`).

## M3: the checker earns its keep

Goal: every file in `examples/fail/` fails with its annotated diagnostic, and
no example from 01 to 06 regresses.

- Null safety: no member access on `T?` without `?.`, `??`, `!`, `if let`.
- Ownership rules 1 to 5 from DESIGN.md, including the closure capture rule
  for connections.
- Object field kinds, generic `object` rejection.
- Binding rules: dependency without notify signal, bound property assigned in
  code.
- `Result` rules: unused `Result`, `?` inside a handler.
- Diagnostic wording matches the `// error:` annotations exactly as substrings.

Check: `make test` runs the fail corpus; each case also has a fixed version
under `tests/check/` that must pass, so a checker that rejects everything
cannot pass.

## M4: generated Qt bindings

Goal: `07-todo`, `08-model`.

- `crates/cute-bindgen`: read `qt6*_metatypes.json`, walk the headers with
  libclang (`clang-sys` against `/usr/lib/llvm-21/lib/libclang.so`), merge,
  emit `.qapi` for QtCore, QtGui, QtWidgets.
- Override files in `bindings/qt6/overrides/` for ownership (`@transfer`,
  `@owned`, `@owned(deleteLater)`, `@tree_child`) and for APIs that do not map
  (variadic, raw pointers to arrays, `QPrivateSignal`).
- Replace the hand-written subsets from M1 and M2 with generated files; the
  earlier examples must still pass.
- `override fn` against C++ virtuals, including pure virtuals and default
  arguments.
- Owned non-QObject returns (`takeItem` returns `owned QListWidgetItem?`).

Check: examples 01 to 08 ok; `cute-bindgen` run twice produces identical
output; a test that fails if any QtWidgets class in metatypes JSON is missing
from the generated `.qapi`.

## M5: QML

Goal: `09-qml-counter`.

- `@qml` emits `QML_ELEMENT` (and `#include <QtQml/qqmlregistration.h>`),
  `@invokable` emits `Q_INVOKABLE`.
- `cute_target_sources` and `qt_add_qml_module` work in either order in
  `CMakeLists.txt` (qmltyperegistrar must see the generated headers' moc
  metatypes).
- QtQml and QtQuick bindings.

Check: examples 01 to 09 ok.

## M6: errors and async

Goal: `10-config`, `11-async`.

- `Result` lowering to `cute::Result`, `?`, `else`, nested enum patterns.
- `async fn` to `QCoro::Task<T>`, `await` on tasks and on signals
  (`qCoro(obj, &T::signal)`), `sleep`, `async fn main` generating the
  application object and the exit path.
- Add QCoro to the build (check whether Debian/Ubuntu packages it; otherwise
  fetch with CMake `FetchContent` pinned to a release tag).

Check: examples 01 to 11 ok.

## M7: tooling

- `#line` directives so gdb and compiler errors point at `.cute` lines
  (check: a test breaks in gdb on a `.cute` line and prints a local).
- `--checked` mode: borrowed locals as `QPointer` with an assertion, `Int`
  narrowing assertions.
- `cutec fmt` (check: formatting every example is a no-op).
- Language server: diagnostics and go-to-definition (check: a scripted LSP
  session against `examples/06-counter`).

## Risks, in the order they would hurt

1. Binding generation quality. Qt's headers use macros, templates and
   overloads that do not map one to one. If M4 drags, ship a hand-curated
   binding set for the classes the examples need and widen it later.
2. Binding dependency tracking through method calls. `"{w.list.count}"` reads
   a property; `"{model.rowCount()}"` calls a method with no notify signal.
   Bindings that call methods are a compile error in version 1 rather than a
   silent non-update.
3. Ownership rules that reject ordinary Qt code. Each `examples/` program is a
   check against this: if the checker forces awkward code in an example, the
   rule changes, not the example.
4. moc and AUTOMOC edge cases with generated headers in the build directory
   (include paths, `Q_OBJECT` detection). Found in M0 and M2, not later.
