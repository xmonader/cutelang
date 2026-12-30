---
title: Ownership
summary: owned, child, weak and borrowed references, moves, lifetimes and objects that Qt owns.
---

## The four kinds

An object is deleted by exactly one owner. The kind of a reference says who.

| Written | Meaning | C++ | Allowed in |
|---------|---------|-----|------------|
| `owned T` | sole owner; deletes at scope exit | `cute::Owned<T>` | locals, fields, parameters, results, list and map elements |
| `child T` | a field whose object has `self` as Qt parent | `cute::Child<T>` | fields, lists and maps of a type |
| `weak T?` | does not keep it alive; reads `null` after deletion | `QPointer<T>` | locals, fields, parameters, lists |
| `T` | borrowed | `cute::Checked<T>` | locals, parameters, containers that are not fields |

`owned`, `child` and `weak` apply to object types. `weak C?` of a `class` is a
weak reference to an instance, and works for a variable, parameter or field.

## Who owns a new object

`Type(...)` with no parent gives an owned object: it is deleted when the
variable that holds it goes out of scope. With a `parent:` argument, or inside a
`tree`, the parent owns it and the variable borrows.

```cute
object Item: QObject {
    prop name: String = ""
    deinit { print("gone {name}") }
}

fn main() {
    let a = Item(name: "a")
    {
        let b = Item(name: "b")
        let c = Item(name: "c", parent: a)
    }
    print("end")
}
```

```output
gone b
end
gone a
gone c
```

A new object that a statement does not store is deleted at the end of that
statement. One made in the header of a `for`, `if let` or `match` lives until
the end of it. A field of an object needs `owned`, `child` or `weak`.

## Fields and parameters

```cute
object Item: QObject {
    prop name: String = ""
    deinit { print("gone {name}") }
}

object Shelf: QObject {
    owned var front: Item? = null
    deinit { print("shelf gone") }

    fn put(item: owned Item) {
        front = item
    }
}

fn main() {
    let s = Shelf()
    s.put(Item(name: "first"))
    s.put(Item(name: "second"))
    print("end")
}
```

```output
gone first
end
shelf gone
gone second
```

Assigning an `owned var` deletes what it held. An `owned var` whose type has a
`?` is the only field that can be moved out of; it is `null` afterwards.

## Moves

Naming an `owned` variable where an `owned` value is expected gives the object
away. The variable cannot be used afterwards.

```cute error
object Item: QObject {}

fn keep(item: owned Item) {}

fn main() {
    let x = Item()
    keep(x)
    keep(x)
}
```

```text
main.cute:8:10: error: `x` was moved and can no longer be used
  8 |     keep(x)
    |          ^
```

Passing an owned object to a Qt parameter that takes it over, such as
`QLayout.addWidget` or `setLayout`, is different: the variable stays usable as a
borrowed reference, because the new owner keeps the object alive.

## Borrowed references

A borrowed reference cannot outlive its owner. The compiler follows it to the
variable, field or temporary that owns the object.

```cute error
object Item: QObject {}

fn make() -> Item {
    Item()
}
```

```text
main.cute:4:5: error: returns a borrowed reference to a new object, which is deleted at the end of its scope
  4 |     Item()
    |     ^^^^^^
```

Return `owned Item` to hand a new object to the caller.

```cute error
object Item: QObject {}

fn main() {
    var kept: Item? = null
    {
        let i = Item()
        kept = i
    }
}
```

```text
main.cute:7:16: error: `kept` would refer to `i`, which is deleted at the end of its scope
  7 |         kept = i
    |                ^
```

A borrowed reference cannot be stored in a field, except inside an interface
value, whose every use is checked: see
[Interfaces](../reference/18-interfaces.md). What the compiler cannot see is
checked at run time. A borrowed reference to a deleted object stops the program.

```cute
object Item: QObject {
    prop n: Int = 1
}

object Box: QObject {
    owned var item: Item? = null
    init() { item = Item() }
    fn drop() { item = null }
}

fn main() {
    let b = Box()
    let i: Item = b.item!
    b.drop()
    print("{i.n}")
}
```

```text
cute: used a borrowed object that was already deleted
```

## `weak`

A `weak` reference reads `null` once the object is gone.

```cute
object Item: QObject {
    prop n: Int = 7
}

fn main() {
    var w: weak Item? = null
    {
        let i = Item()
        w = i
        print("{w?.n ?? 0}")
    }
    print("{w == null}")
}
```

```output
7
true
```

## `child`

A `child` field is assigned from a new object made with `parent: self`, from a
`tree`, or from a local after `x.setParent(self)`. Using one whose object is gone
stops the program.

```cute error
object Item: QObject {}

object Window: QObject {
    child var item: Item? = null

    fn set() { item = Item() }
}
```

```text
main.cute:6:23: error: a `child` field can only hold an object created with `parent: self`
  6 |     fn set() { item = Item() }
    |                       ^^^^^^
```

## Deleting an object

`deinit` runs first, then what the object's lists and `owned` fields hold is
deleted, all while every field is still there. A method that has deleted the
object it runs on, directly or through a handler it ran, cannot use `self`,
a field or a method of it afterwards: doing so stops the program.

```cute
object Leaf: QObject {
    prop tag: String = ""
    deinit { print("deinit {tag}") }
}

object Root: QObject {
    child var kid: Leaf
    owned var own: Leaf = Leaf(tag: "owned")

    init() { kid = Leaf(tag: "child", parent: self) }
    deinit { print("deinit root") }
}

fn main() {
    let r = Root()
}
```

```output
deinit root
deinit owned
deinit child
```

## Structs and classes

A `struct` is copied, so it cannot own an object.

```cute error
object Item: QObject {}

struct Holder {
    item: owned Item
}
```

```text
main.cute:4:5: error: a `struct` is copied, so it cannot own an object; use a `class`
  4 |     item: owned Item
    |     ^^^^
```

A class can, and its instance deletes what it owns when the last reference goes.

## Items that are not QObjects

Items such as `QListWidgetItem`, `QTreeWidgetItem`, `QTableWidgetItem`,
`QStandardItem`, `QGraphicsItem` and layout items are owned by what holds them.
The result of `w.item(0)` or `scene.addRect(..)` is borrowed from its receiver.
A call that can leave an item with no owner gives it back as `owned`:
`scene.removeItem`, `setParentItem`, `setGroup`, `removeFromGroup`,
`removeChild` and `removeItem` of a layout. A result that is not stored deletes
the item at the end of the statement.

```cute error
import Qt.Widgets

fn main(args: [String]) {
    let app = QApplication(args)
    let scene = QGraphicsScene()
    let rect = QGraphicsRectItem()
    scene.addItem(rect)
    scene.removeItem(rect)
    print("{rect.x()}")
}
```

```text
main.cute:9:13: error: `rect` was deleted by `removeItem`; keep the result to go on using it
  9 |     print("{rect.x()}")
    |             ^^^^
```

`clear()` and the deletion of the owner are noticed: using an item afterwards
stops the program, and a nullable reference reads `null`.

```cute
import Qt.Widgets

fn main(args: [String]) {
    let app = QApplication(args)
    let list = QListWidget()
    list.addItem("one")
    let first: QListWidgetItem? = list.item(0)
    list.clear()
    print("{first == null}")
}
```

```output
true
```

What is not noticed: `delete` in C++ and items that Qt deletes on its own, such
as a row Qt removes by itself. See [Known limits](../reference/27-known-limits.md).
