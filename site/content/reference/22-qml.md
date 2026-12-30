---
title: QML
summary: Exposing objects to QML, which types cross, and how values that QML passes are checked.
---

## Exposing objects

`import Qt.Qml` or `Qt.Quick`. `@qml` on an `object` registers it as a QML type
(`QML_ELEMENT` in the generated header). Its `prop`s, signals and `@invokable`
methods are usable from QML.

```cute
import Qt.Quick

@qml
object Counter: QObject {
    prop value: Int = 0
    prop step: Int = 1

    @invokable fn increment() { value += step }
    @invokable fn reset() { value = 0 }
}

fn main(args: [String]) -> Int {
    let app = QGuiApplication(args)
    let engine = QQmlApplicationEngine()
    engine.loadFromModule("Counter", "Main")
    app.exec()
}
```

The CMake file declares the QML module with `qt_add_qml_module`; the example
`examples/09-qml-counter` is complete. A `@qml` object can be created from QML
when its `init` can be called without arguments, and is uncreatable otherwise;
methods can still hand it to QML.

## Which objects QML reaches

The `@qml` objects, the objects with `@invokable` methods, and the objects that
their properties, signals and methods name. A subclass of one is part of the
interface too; a member of it that QML cannot use keeps its C++ form and is not
an error.

## Types that can cross

Properties, signal arguments, parameters and results of `@invokable` methods and
slots, and the fields of structs among them, may use:

- `Int` and the other numbers, `Bool`, `String`, Qt enums and enums without
  values;
- bound Qt value types such as `QPoint`, `QColor`, `QDate`, `QUrl` or
  `QVariant`, but not views such as `QStringView`;
- QObjects, structs and lists of the above;
- `T?` of a value (QML sees the value or `null`) and `[String: V]` (an object);
- `Set<T>` only as a result or signal argument.

```cute
import Qt.Qml

enum Mode {
    Off
    On
}

struct Row {
    title: String
    done: Bool = false
}

@qml object Model: QObject {
    prop mode: Mode = Mode.Off
    prop rows: [Row] = []
    prop selected: Int? = null
    prop titles: [String: Int] = [:]
    signal changed(tags: Set<String>)

    @invokable fn add(title: String) { rows.append(Row(title: title)) }
}

fn main() {}
```

Anything else is refused, and the message says what to write instead.

```cute error
import Qt.Qml

enum Shape {
    Square(side: Int)
    Empty
}

@qml object O: QObject {
    @invokable fn draw(s: Shape) {}
}
```

```text
main.cute:9:19: error: parameter `s` of `O.draw` has the type `Shape`, which QML cannot use; use an enum without values, and pass the values on their own
  9 |     @invokable fn draw(s: Shape) {}
    |                   ^^^^
```

```cute error
import Qt.Qml

@qml object O: QObject {
    @invokable fn load() -> Result<Int, String> { Ok(1) }
}
```

```text
main.cute:4:19: error: the result of `O.load` has the type `Result<Int, String>`, which QML cannot use; return `T?`, or report the error through a signal
  4 |     @invokable fn load() -> Result<Int, String> { Ok(1) }
    |                   ^^^^
```

```cute error
import Qt.Qml

@qml object O: QObject {
    @invokable async fn load() {}
}
```

```text
main.cute:4:25: error: QML cannot wait for an `async fn`; make it a plain `fn` that reports through a signal
  4 |     @invokable async fn load() {}
    |                         ^^^^
```

```cute error
import Qt.Qml

@qml object O: QObject {
    @invokable fn take(tags: Set<Int>) {}
}
```

```text
main.cute:4:19: error: parameter `tags` of `O.take` has the type `Set<Int>`, which QML cannot use; a set that QML passes arrives empty, so use a list `[T]`
  4 |     @invokable fn take(tags: Set<Int>) {}
    |                   ^^^^
```

## Values that QML passes

For `@invokable` methods, a value that does not fit its parameter is a
JavaScript error naming the method and parameter, and the method does not run:

```text
cute: Backend.count: parameter `words` cannot take this array
```

Numbers are not rounded or cut: `1.5` is not an `Int`, `300` is not an `Int8`.
`null` is not `0` or `""`. Strings that read as numbers are accepted for
numbers, and numbers and URLs for `String`. An enum of the program takes the
numbers of its cases only. A write from QML to a property or struct field with
an enum type that does not fit is not stored, and a warning names the property.
A `null` object for a non-nullable parameter of an `@invokable` method, a slot
of a reachable object or a signal stops the program or, for a signal, keeps the
Cute handlers from running. A slot that is not `@invokable` checks only enums of
the program, lists, maps and nullable values.

Elements of a list are converted by `QVariant`: pass `Qt.point(1, 2)` for a
`[QPoint]`, not `{ x: 1, y: 2 }`.

## Signals with converted arguments

A signal with a nullable, map or enum argument is two C++ signals:
`cute_sig_name` with the typed values, which `on`, `.connect` and `await` use,
and `name`, which QML handles. QML handlers run before Cute handlers. A method
that replaces a method of Qt keeps Qt's signature, so it cannot take or return a
nullable value or a map.
