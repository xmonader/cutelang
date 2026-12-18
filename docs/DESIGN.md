# Cute: a Vala-style language for Qt 6

Status: design draft, 2026-12-18. Nothing is implemented yet.

## Goal

Vala gives GTK developers a C#-like language that compiles to plain C on top of
the GObject type system, so signals, properties and reference counting become
syntax instead of boilerplate. Cute does the same for Qt: a C#-like language
that compiles to ordinary C++ on top of QObject, so `Q_OBJECT`, `Q_PROPERTY`,
signal declarations, notify signals, connection contexts and parent/child
ownership become syntax that the compiler checks.

What a user gets:

- `.cute` files compile to `.h`/`.cpp` pairs that any Qt 6 CMake project builds.
  No runtime library beyond a small header-only support file.
- Full access to the Qt 6 API through generated binding files (`.qapi`), the
  way Vala uses `.vapi` files generated from GObject introspection.
- Compile-time checks that Qt leaves to the programmer: null safety, QObject
  ownership, connections that outlive their receivers.

Non-goals for version 1: a new GUI toolkit, a garbage collector, running
without a C++ compiler, binding arbitrary non-Qt C++ libraries automatically.

## A taste of the language

```cute
using Qt.Widgets;

class CounterWindow : QWidget {
    property int count { get; set; notify; } = 0;

    child QLabel label;          // owned by this widget through Qt's parent tree
    child QPushButton button;

    construct(QWidget? parent = null) : base(parent) {
        label = new QLabel("0", parent: this);
        button = new QPushButton("Increment", parent: this);
        var layout = new QVBoxLayout(this);
        layout.addWidget(label);
        layout.addWidget(button);

        button.clicked.connect(() => count += 1);
        countChanged.connect(() => label.text = "$count");
    }
}

int main(string[] args) {
    var app = new QApplication(args);
    var win = new CounterWindow();   // no parent: type is `owned CounterWindow`
    win.show();
    return app.exec();
}
```

The header the compiler emits for the class (abridged):

```cpp
class CounterWindow : public QWidget {
    Q_OBJECT
    Q_PROPERTY(int count READ count WRITE setCount NOTIFY countChanged)
public:
    explicit CounterWindow(QWidget* parent = nullptr);
    int count() const { return m_count; }
    void setCount(int v) { if (m_count == v) return; m_count = v; emit countChanged(); }
Q_SIGNALS:
    void countChanged();
private:
    int m_count = 0;
    QLabel* label = nullptr;
    QPushButton* button = nullptr;
};
```

and in the `.cpp`, each `connect` gets `this` as its context object, because the
lambda touches `this`. Qt then drops the connection when the window dies, which
is the most common dangling-lambda bug in hand-written Qt code.

## Mapping from Cute to C++

| Cute | C++ / Qt |
|------|----------|
| `class Foo : QObject` (or any QObject subclass) | `class Foo : public QObject { Q_OBJECT ... }`, heap-allocated |
| `class Foo` with no QObject base | reference-counted class, `std::shared_ptr<Foo>` |
| `struct Foo` | plain C++ value type, copyable |
| `property T x { get; set; notify; }` | `Q_PROPERTY` + getter + setter with equality check + `xChanged` signal |
| `signal void done(int code);` | declaration under `Q_SIGNALS:` |
| `obj.sig.connect(f)` | `QObject::connect(obj, &T::sig, ctx, f)`, returns a `Connection` handle |
| `string` | `QString` (literals lower to `u"..."_s`) |
| `List<T>`, `Map<K,V>`, `Set<T>` | `QList<T>`, `QHash<K,V>`, `QSet<T>` |
| `T?` | nullable; non-null by default |
| `throws E` | `cute::Result<T, E>` return value (see Errors) |
| `async T f()` | C++20 coroutine (phase 6) |
| `Qt.AlignLeft | Qt.AlignTop` | `Qt::AlignLeft | Qt::AlignTop` (QFlags) |
| `"$count items"` | `QString` built with `QStringLiteral("%1 items").arg(count)` |

Qt names keep their C++ spelling (`addWidget`, `setText`). Vala renames GObject
names into its own convention; Cute does not, because Qt's camelCase already
reads like the language and renaming would make every Qt doc page harder to use.

## Ownership model

This is the part Vala does not solve for us. GObject is reference counted;
QObject is not. Qt objects are owned by a parent, by a smart pointer, or by
nobody (leak). Cute makes the owner part of the type.

Reference kinds for QObject types:

| Written | Meaning | Lowers to | Allowed in |
|---------|---------|-----------|------------|
| `owned Foo` | sole owner, deletes on scope exit | `std::unique_ptr<Foo>` | locals, fields, returns |
| `child Foo` | field whose object has `this` as its Qt parent | `Foo*` | fields only |
| `weak Foo?` | does not keep it alive, reads as null after deletion | `QPointer<Foo>` | locals, fields |
| `Foo` | borrowed for the current call | `Foo*` | locals, parameters |

Rules the checker enforces:

1. `new Foo(...)` with no parent argument has type `owned Foo`. With a non-null
   parent argument it has type `Foo` (borrowed): the parent owns it.
2. A parent argument of nullable type is an error ("parent may be null, so
   ownership is unknown"). Pass `null` explicitly or a non-null value.
3. Passing an `owned` value to a parameter marked `[transfer]` in the bindings
   (for example `QLayout.addWidget`, `QWidget.setLayout`) releases the
   `unique_ptr`. The variable keeps working as a borrowed reference afterwards,
   since the new parent keeps the object alive. This differs from a Rust move on
   purpose: it matches how Qt code is written.
4. A `child` field may only be assigned from `new X(parent: this)` or from a
   value transferred to `this`.
5. Borrowed references cannot be stored in fields or captured by a lambda that
   outlives the call, except through `weak`.
6. Generic QObject classes are rejected: moc cannot process class templates.
   Generic non-QObject classes are fine and lower to templates.

Known hole, stated up front: a borrowed local can still dangle if a call made
through it deletes the object synchronously (for example a slot that does
`delete sender()`). Vala has the same hole with `unowned`. A `--checked` build
mode will lower borrowed locals to `QPointer` with an assertion on each access,
so debug builds catch it.

## Errors

Qt documents that throwing an exception out of a slot invoked by a signal is
undefined behaviour, so Cute does not lower `throws` to C++ exceptions.

```cute
string readConfig(string path) throws IOError {
    var f = new QFile(path);
    if (!f.open(QIODevice.ReadOnly)) throw new IOError.open(f.errorString());
    return string.fromUtf8(f.readAll());
}

var text = try readConfig(path);            // propagates to the caller
var text = readConfig(path) catch (e) "";   // handles locally
```

Lowering: `cute::Result<T, E>` (a small header-only type in `runtime/`, since
`std::expected` needs C++23 and the baseline is C++20). A signal handler or slot
cannot be declared `throws`: errors must be handled before control returns to
the event loop, and the checker enforces that.

## Bindings: how Cute sees the Qt API

Vala reads GObject introspection data. Qt has no equivalent covering its whole
API, so bindings come from two sources, merged by a tool called `cute-bindgen`:

1. Qt's installed metatypes JSON (`/usr/lib/x86_64-linux-gnu/qt6/metatypes/`).
   Checked on this machine with Qt 6.10.2: it lists properties, signals, slots,
   invokables and enums for QObject classes. It does not list ordinary methods
   (for `QPushButton` the `methods` list is empty) and has no entry at all for
   value types such as `QString`.
2. libclang over the Qt headers, for everything else: plain methods,
   constructors, overloads, default arguments, value types, templates, enums
   in namespaces. libclang 21 is installed at `/usr/lib/llvm-21/lib/libclang.so`.

Ownership is the part neither source records. Qt's documentation says "takes
ownership" in prose only. `cute-bindgen` applies one heuristic (a parameter
named `parent` of QObject pointer type is a parent parameter) and reads
hand-maintained override files for the rest (`addWidget` transfers, `setModel`
does not). PySide's typesystem XML files already record this for most of Qt and
are a good reference while writing overrides. They are LGPL-licensed, so
copying their data into this repository needs a licence decision; reading them
as a reference does not.

Output is `.qapi` files in Cute syntax:

```cute
[cpp(header = "QtWidgets/qpushbutton.h")]
extern class QPushButton : QAbstractButton {
    construct(QWidget? parent = null);
    construct(string text, QWidget? parent = null);
    property bool flat;
    property bool autoDefault;
    void setMenu([transfer(none)] QMenu? menu);
    slot void showMenu();
}
```

The generated `.qapi` files are committed, so users of Cute do not need libclang.

## Compiler architecture

Implementation language: Rust. One static binary for the compiler, good
libraries for parsing and diagnostics, and `clang-sys` for the binding
generator. (Go would also work; Rust wins on enums and pattern matching for the
type checker.)

Pipeline:

```
.cute ──lex──▶ tokens ──parse──▶ AST ──resolve──▶ (with .qapi) symbol table
      ──check──▶ types, nullability, ownership ──lower──▶ C++ IR ──emit──▶ .h + .cpp
```

- Each `.cute` file produces one header and one source file. Headers with
  QObject classes go through moc, which CMake's AUTOMOC already does.
- The compiler does not generate moc output itself. moc's output format changes
  between Qt versions (`Q_MOC_OUTPUT_REVISION`), and running the real moc keeps
  Cute compatible with Qt Creator, qmltyperegistrar and the QML tooling.
- Emitted code carries `#line` directives so gdb, lldb and compiler errors point
  at `.cute` lines.
- Emitted code must build with `-Wall -Wextra -Werror` under both GCC and Clang.

Environment gotcha found during this check: the `moc` on `PATH` here is Qt 5's
(`moc 5.15.18`); Qt 6's is `/usr/lib/qt6/libexec/moc`. The build integration
must take moc from `find_package(Qt6)` and never from `PATH`.

Build integration is a CMake module:

```cmake
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
qt_add_executable(counter)
cute_target_sources(counter main.cute counter_window.cute)
target_link_libraries(counter PRIVATE Qt6::Widgets)
```

`cute_target_sources` adds a custom command that runs `cutec` and adds the
generated files to the target, so AUTOMOC and `qt_add_qml_module` see them like
hand-written C++.

Baseline: Qt 6.5 or newer, C++20, CMake 3.21 or newer. Tested here against
Qt 6.10.2, GCC 15.2, Clang 21.1, CMake 4.2.

## Repository layout

```
Makefile                 build, test, lint, verify
Cargo.toml               workspace
crates/cutec/            compiler
crates/cute-bindgen/     .qapi generator (libclang + metatypes JSON)
runtime/cute/            header-only support: result.h, interpolation helpers
bindings/qt6/            generated .qapi files + overrides/
cmake/                   CuteConfig.cmake
tests/parse/             parser golden tests
tests/check/             programs that must type-check
tests/fail/              programs that must fail, with expected diagnostics
tests/emit/              golden C++ output
tests/run/               compile, build with CMake, run, compare stdout
examples/
```

Test layers, cheapest first: parser goldens, checker pass/fail cases with
expected diagnostic text and span, emitted-C++ goldens, then end-to-end run
tests that build with CMake and compare stdout. Widget tests run with
`QT_QPA_PLATFORM=offscreen` so they work without a display.

## Milestones

Each milestone ends with a command that proves it.

| # | Scope | Done when |
|---|-------|-----------|
| M0 | Makefile, cargo workspace, CMake module, `hello.cute` with functions and `qDebug` | `make verify` builds `examples/hello` and its stdout matches |
| M1 | Core language: locals, control flow, structs, string interpolation, `List`/`Map`, hand-written QtCore `.qapi` subset | `tests/run` corpus passes on GCC and Clang |
| M2 | QObject classes: properties with notify, signals, `connect` with automatic context, constructors with parent | signal/property run tests pass; generated headers pass moc with `-Werror` |
| M3 | Checker: null safety and the ownership rules above, diagnostics with source spans | every `tests/fail` case reports the expected error at the expected line |
| M4 | `cute-bindgen` for QtCore, QtGui, QtWidgets plus ownership overrides | the counter example above runs offscreen and a click test passes |
| M5 | QML: `[QmlElement]`, `qt_add_qml_module` integration | a QML app with a Cute backend object loads and updates a property |
| M6 | Errors (`throws`, `try`, `catch`) and `async` on C++20 coroutines | error and async run tests pass, including a network fetch against a local server |
| M7 | Tooling: formatter, language server, `--checked` mode | LSP answers go-to-definition and diagnostics in an editor test |

M0 to M2 is the smallest version that shows the idea working. M3 is where Cute
becomes safer than hand-written Qt, which is the reason to use it at all.

## Open decisions

1. Ownership strictness: the rules above make ownership errors compile errors.
   The looser alternative is Vala's approach (annotations exist but the compiler
   trusts the programmer). Strict costs more checker work in M3 and some
   friction when porting C++ code; loose costs the main safety argument.
   Recommendation: strict.
2. Async runtime: depend on QCoro (MIT licence, maintained, already bridges
   QFuture, QNetworkReply and timers to coroutines) or write a minimal one.
   Recommendation: QCoro, decided at M6.
3. PySide typesystem data for ownership overrides: reference only, or import
   with an LGPL compliance plan.
