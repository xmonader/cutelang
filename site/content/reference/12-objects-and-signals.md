---
title: Objects, properties and signals
summary: object declarations, members, construction, inheritance, signals, handlers and connections.
---

## Declaration

```text
object Name: Base, Interface { members }
```

An `object` is a QObject subclass. Without a base it is a `QObject`. A base may
be a Qt class, such as `QWidget`, or another `object`. After the base come the
interfaces it conforms to.

| Member | Meaning |
|--------|---------|
| `prop name: T = value` | a `Q_PROPERTY` with a `nameChanged` signal |
| `var name: T = value`, `let` | a plain field, no signal |
| `owned var`, `child var`, `weak var` | object fields, see [Ownership](../reference/14-ownership.md) |
| `signal name(a: T)` | a signal |
| `init(...) { }`, `deinit { }` | construction and destruction |
| `fn`, `override fn`, `slot fn`, `@invokable fn` | methods |
| `on signal(a) { }` | handler for an own or child signal |
| `tree { }` | child objects, see [Trees and bindings](../reference/13-trees-and-bindings.md) |

An object field must be `owned`, `child` or `weak`.

```cute error
object Tasks: QObject {}

object Board: QObject {
    var list: Tasks = Tasks()
}
```

```text
main.cute:4:9: error: object-typed field needs `owned`, `child` or `weak`
  4 |     var list: Tasks = Tasks()
    |         ^^^^
```

Generic objects are not possible, because moc cannot process class templates.

```cute error
object Box<T>: QObject {}
```

```text
main.cute:1:8: error: object types cannot be generic
  1 | object Box<T>: QObject {}
    |        ^^^
```

## Construction

`Type(args)`. Named arguments that match `init` parameters go to `init`; other
named arguments must name writable properties and are set after construction.
An object without `init` takes an optional `parent`. An object is a new owned
object unless it has a parent.

```cute
object Item: QObject {
    prop count: Int = 0
}

fn main() {
    let top = Item(count: 3, objectName: "top")
    let child = Item(parent: top)
    print("{top.count} {top.objectName} {child.parent() == top}")
}
```

```output
3 top true
```

`@parent` marks the parameter of an `init` that sets the Qt parent. A nullable
value cannot be passed as `parent`, because ownership would be unknown.

```cute error
fn main() {
    let p: QObject? = null
    let o = QObject(parent: p)
}
```

```text
main.cute:3:29: error: parent may be null, so ownership is unknown
  3 |     let o = QObject(parent: p)
    |                             ^
```

A constructor starts with the field defaults and the constant properties of the
`tree`, then runs `init`, then starts the bindings and handlers.

## Inheritance

`override fn` replaces a method of the base, and `super.name(args)` calls it.
`super.init(args)`, the first statement of an `init`, passes arguments to the
base; it is required when the base cannot be created without arguments.

```cute
object Shape: QObject {
    prop name: String = ""

    init(name: String) {
        self.name = name
    }

    fn describe() -> String { "shape {name}" }
}

object Square: Shape {
    init() { super.init("square") }
    override fn describe() -> String { super.describe() + ", four sides" }
}

fn main() {
    let s = Square()
    print(s.describe())
}
```

```output
shape square, four sides
```

A method can override a Qt virtual method of the base with the same signature,
as `paintEvent` or `sizeHint`. Within one module no mark is needed on the base
method. Another module can override only `@virtual` methods, Qt virtuals and
interface methods: see [Modules](../reference/21-modules.md).

## Properties

Assigning a `prop` emits `nameChanged` when the new value differs from the old
one. `x += e` on a `prop` calls the setter. A `prop` has a change signal that
bindings and handlers follow; a `var` has none. A `prop` cannot be named after a
C++ keyword, cannot own objects, and a `prop` of an object type must be `weak`.

```cute
object Thermostat: QObject {
    prop target: Int = 20

    on targetChanged {
        print("target {target}")
    }
}

fn main() {
    let t = Thermostat()
    t.target = 20
    t.target = 21
    t.target += 1
}
```

```output
target 21
target 22
```

## Signals and handlers

A signal is emitted by calling it: `changed(3)`. Handlers are written with `on`.

| Form | Context |
|------|---------|
| `on sig(a) { }` in an object | `self` |
| `on field.sig(a) { }` in an object | `self` |
| `on obj.sig(a) { }` in a free function | `obj` |
| `on obj.sig(a) in ctx { }` | `ctx` |

The connection ends when the sender or the context is destroyed. The parameter
list may be shorter than the signal's. A connection closure captures plain
values by copy and cannot capture a `var`.

```cute error
object Bell: QObject {
    signal rang()
}

fn main() {
    let b = Bell()
    var n = 0
    on b.rang { n += 1 }
}
```

```text
main.cute:8:17: error: closure captures `n`, which is a `var`; copy it into a `let` first
  8 |     on b.rang { n += 1 }
    |                 ^
```

`obj.sig.connect(value)` takes a closure or a function name and returns a
`Connection`; `disconnect()` ends it and returns whether it was still
connected.

```cute
object Feed: QObject {
    signal got(n: Int)

    slot fn log(n: Int) { print("slot {n}") }

    on got(n) { print("own {n}") }
}

fn main() {
    let f = Feed()
    f.got.connect(f.log)
    let link = f.got.connect(|n| print("closure {n}"))
    f.got(1)
    print("{link.disconnect()} {link.disconnect()}")
    f.got(2)
}
```

```output
own 1
slot 1
closure 1
true false
own 2
slot 2
```

A signal is not a method: there is no `emit` call on it.

```cute error
object Feed: QObject {
    signal got()
}

fn main() {
    let f = Feed()
    f.got.emit()
}
```

```text
main.cute:7:7: error: `got` is a signal; use `on`, `.connect` or `await`
  7 |     f.got.emit()
    |       ^^^
```

`QTimer.singleShot(ms, context, closure)` calls the closure once, after `ms`
milliseconds, unless `context` was deleted by then.

In a method of a `class` or `struct` a handler cannot use `self`, because
nothing would disconnect it when `self` goes away.

## `deinit`

`deinit` runs when the object is deleted, while all its fields are still there,
also those of a derived class. Then what its lists and `owned` fields hold is
deleted. The `deinit` of a base class follows that of the derived class. A
handler never runs once the object's own fields are being destroyed, so
`on destroyed` for `self` is an error.

```cute error
object Door: QObject {
    on destroyed {
        print("bye")
    }
}
```

```text
main.cute:2:5: error: `destroyed` is emitted after the fields are gone; use `deinit`
  2 |     on destroyed {
    |     ^^^^^^^^^^^^
```

## Classes over items

An `object` may also derive from `QGraphicsItem` and its subclasses,
`QLayoutItem`, `QSpacerItem`, `QListWidgetItem`, `QTreeWidgetItem`,
`QTableWidgetItem`, `QStandardItem`, `QTextBlockUserData` and `QUndoCommand`.
Such a class is not a QObject: no `signal`, `prop`, `slot`, `on` handler, `tree`
or `async fn`, and no member may have the name of one of the Qt base.
`QRunnable` cannot be a base.

```cute error
import Qt.Widgets

object Row: QListWidgetItem {
    prop x: Int = 0
    init(label: String) { super.init(label) }
}
```

```text
main.cute:4:10: error: `Row` is not a QObject, so it cannot have a `prop`; use a function field
  4 |     prop x: Int = 0
    |          ^
```

## Qt threads

Only code marked `@unchecked` may derive from `QThread`, construct one, or call
`moveToThread` and the thread pool functions. Nothing checks what such a thread
touches. Prefer `background`, in
[Async and background work](../reference/20-async-and-background.md).

```cute error
object Worker: QThread {
    override fn run() {}
}
```

```text
main.cute:1:8: error: nothing checks what a Qt thread touches: use `background`, or mark `Worker` with `@unchecked`
  1 | object Worker: QThread {
    |        ^^^^^^
```

```cute
@unchecked object Worker: QThread {
    var n: Int = 0
    override fn run() { n += 1 }
}

fn main() {}
```
