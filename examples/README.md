# Target examples

These programs define what Cute must do. None of them compiles yet. Each
milestone in `docs/PLAN.md` is done when its examples build and their output
matches `expected.txt` exactly.

How the example runner (`make examples`, built in M0) treats a directory:

1. Configure and build it with CMake (each directory has its own
   `CMakeLists.txt` using `cute_target_sources`, which is also the build
   integration users will copy).
2. Run the binary with the example directory as working directory, the
   arguments from `args` if that file exists, and `QT_QPA_PLATFORM=offscreen`.
3. Compare stdout with `expected.txt` byte for byte, and require exit code 0.

| Example | Milestone | What it exercises |
|---------|-----------|-------------------|
| `01-hello` | M0 | `fn main`, `print`, the whole pipeline down to a binary |
| `02-basics` | M1 | structs with methods, enums with payloads, `match`, ranges, closures, `T?`, `??`, `if let`, interpolation |
| `03-wordcount` | M1 | `[K: V]` as `QHash`, `QString` methods (`split`), `sorted()` |
| `04-signals` | M2 | `object`, `prop` with automatic notify, `signal`, `on` inside an object, `on x.sig in ctx` from a free function |
| `05-ownership` | M2 | `owned` locals, `parent:` construction, `weak`, `deinit`, destruction order, `@transfer` (`setParent`) |
| `06-counter` | M2 | `tree` blocks, `as name` children, live bindings, handlers on children, QtWidgets from hand-written bindings |
| `07-todo` | M4 | generated QtWidgets bindings, nested layouts, binding on another child's property, owned return (`takeItem`), `!` |
| `08-model` | M4 | `override fn` on a Qt abstract class, `QVariant`, model signals with arguments, non-transfer pointer parameter (`setModel`) |
| `09-qml-counter` | M5 | `@qml`, `@invokable`, `qt_add_qml_module`, a QML file driving a Cute object |
| `10-config` | M6 | `Result`, `?`, `expr else { fallback }`, exhaustive `match` on nested enum patterns |
| `11-async` | M6 | `async fn`, `await` on a coroutine and on a signal, `async fn main`, owned reply with `deleteLater` |
| `fail/` | M3 | programs that must not compile; see below |

## Failure cases

Each file in `fail/` has exactly one line ending in `// error: <text>`. The
compiler must exit non-zero, and its first diagnostic must point at that line
and contain `<text>`. The texts are the agreed wording of the diagnostics.

## Qt behaviour these outputs assume

The expected outputs rely on Qt behaviour that has not been checked yet by
running C++ against Qt 6.10. Each is confirmed (or the example fixed) when its
milestone starts:

- `QAbstractButton::click()` does nothing on a disabled button (06).
- `QListWidget` exposes `count` as a property (07).
- `QNetworkAccessManager` on a missing `file://` URL finishes with
  `ContentNotFoundError` (11).
- `Qt.quit()` from a QML `Timer` ends `app.exec()` with code 0 (09).
