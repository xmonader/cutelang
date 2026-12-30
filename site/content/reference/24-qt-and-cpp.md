---
title: Qt classes and C++
summary: How Qt is called, the value conversions, binding attributes, as?, findChild and the limits of C++ interop.
---

## Calling Qt

Qt classes come from bindings generated from the headers of Qt, visible after
`import`. Methods are called as in C++, constructors as `Type(args)`, enums as
`Qt.AlignLeft`, nested types with a dot (`QTextEdit.ExtraSelection()`), and
static functions on the type (`QDate.currentDate()`). Cute has no `const`: a
value Qt declares `const`, such as the `mimeData()` of a drop event, must not be
changed.

```cute
import Qt.Gui

fn main() {
    let c = QColor("#abcdef")
    print(QVariant(c).toColor().name())
    print(String.number(255, 16))
}
```

```output
#abcdef
ff
```

## Differences at the boundary

| C++ | In Cute |
|-----|---------|
| `int` parameters and results | `Int` converts; a `--checked` build asserts it fits |
| `QStringView`, `const char *` and other view results | a `String` or `QByteArray`, copied at once |
| `T *` or `T &` that C++ writes | a `var` of exactly that type |
| methods where null differs from empty | take `null` |
| `QVariant` of values | `QVariant(x)`, read back with `toColor()`, `toFont()`, ... |
| `QByteArray` bytes | `data[i]`, `data.at(i)` give 0 to 255 and stop outside |
| free functions starting with `q` | called by name |

```cute
fn main() {
    var ok = false
    let n = "2.5".toDouble(ok)
    print("{n} {ok}")
    print("{qMax(3, 9)}")
}
```

```output
2.5 true
9
```

## Casts and children

`x as? Editor` is `qobject_cast`: `x` as an `Editor`, or `null`. The result is
borrowed from the same owner as `x`. To reach a member at once, write
`(x as? Editor)?.path`. There is no unchecked cast. `as?` does not cast a value
of an interface. `w.findChild<QPushButton>("ok")` looks among the children of a
QObject, recursively, for that class and name, and gives `QPushButton?`.

```cute
import Qt.Widgets

fn main(args: [String]) {
    let app = QApplication(args)
    let box = QWidget()
    let button = QPushButton("OK", parent: box)
    button.objectName = "ok"
    print("{box.findChild<QPushButton>("ok")?.text ?? "none"}")
    let w: QWidget = button
    print((w as? QPushButton)?.text ?? "no")
}
```

```output
OK
OK
```

```cute error
import Qt.Widgets

fn main(args: [String]) {
    let app = QApplication(args)
    let w = QLabel("a")
    let x = w as? QObject
}
```

```text
main.cute:6:13: error: this is already a `QObject`; `as?` is for a subclass of `QLabel`
  6 |     let x = w as? QObject
    |             ^^^^^^^^^^^^^
```

## Devices that are kept

A stream, reader, writer or painter keeps the device it was given, and the
device stays until that object is gone. A painter on a picture that is a value
(`QImage`, `QPixmap`, `QPicture`) needs the picture to stay: declare it before
the painter, or call `end`. A picture that goes or is assigned meanwhile stops
the program. A `QSqlQuery` cannot be copied: naming a local one where its value
is needed moves it.

```cute error
import Qt.Sql

fn main() {
    let q = QSqlQuery()
    let r = q
    print("{q.isActive()}")
}
```

```text
main.cute:6:13: error: `q` was moved and can no longer be used
  6 |     print("{q.isActive()}")
    |             ^
```

## Calling your own C++

A Cute program cannot call C++ of its own: a function without a body is refused
outside the bindings, including `@cpp` and `extern` declarations.

```cute error
@cpp(header: "mathx.h", name: "mathx::gcd")
extern fn gcd(a: Int, b: Int) -> Int
```

```text
main.cute:2:11: error: `gcd` needs a body
  2 | extern fn gcd(a: Int, b: Int) -> Int
    |           ^^^
```

The programs in `apps/` that need C++ link a library that works through
something Cute already calls: `apps/sqlview` registers SQLite functions in C++
and calls them from SQL.

## Using Cute from C++

`cutec compile` writes a header and a source file for each `.cute` file. An
`object` is an ordinary `QObject` subclass with `Q_PROPERTY`s and signals, a
`struct` a C++ struct with `==` and `qHash`, free functions are in the namespace
`cute_fn`, constants in `cute_const`, and a module with a name is a C++
namespace. `#line` directives make compiler errors and debuggers point at the
`.cute` file. The generated names are not a stable interface.

## Binding attributes

Bindings use attributes to say what C++ does not. They also appear in user code
where listed.

| Attribute | Meaning | In user code |
|-----------|---------|--------------|
| `@qml` | the object is a QML type | yes |
| `@invokable` | the method is callable from QML | yes |
| `@parent` | constructor parameter that sets the Qt parent | yes |
| `@stored` | a function parameter that may be kept | yes |
| `@virtual` | other modules may override | yes |
| `@unchecked` | code that touches Qt threads | yes |
| `@background` | checked to be safe in a job | yes |
| `@timeout(ms)` | limit of an `async test` | tests |
| `@transfer` | the parameter takes ownership | bindings |
| `@owned`, `@owned(deleteLater)` | the caller owns the result | bindings |
| `@tree_child` | how a nested object attaches | bindings |
| `@cpp(header, name)` | the C++ declaration | bindings |
| `@static` | a static function; refused in user types | bindings |
| `@cstr`, `@cptr`, `@out`, `@outref`, `@view`, `@nullable` | how C++ passes a value | bindings |
| `@lends`, `@releases`, `@clears`, `@drops` and others | who owns items | bindings |

The committed bindings describe Qt 6.10.2. They are in `bindings/qt6` and are
made by `cute-bindgen` with `make bindings`, which needs libclang. A function
whose required parameter or result Cute cannot spell, such as a raw buffer or a
function pointer, is left out.
