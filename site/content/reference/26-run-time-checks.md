---
title: Run-time checks
summary: What stops a program at run time, the messages, the exit code and the --checked build.
---

## How a program stops

Where a rule can only be checked at run time, the program prints a message that
begins with `cute:` on standard error and aborts. The exit code is 134 on Linux.
There is no way to catch it.

## Arithmetic and conversion

```cute
fn main() {
    let zero = 0
    print("{1 / zero}")
}
```

```text
cute: division by zero
```

`%` by zero gives the same message. `Int(x)` of a number outside the range of
`Int`:

```cute
fn main() {
    print("{Int(1.0e30)}")
}
```

```text
cute: `Int(...)` of a number outside the range of `Int`
```

`Int` addition, subtraction and multiplication wrap and do not stop.

## Null and indices

```cute
fn main() {
    let x: Int? = null
    print("{x!}")
}
```

```text
cute: main.cute:3: `x` is null
```

```cute
fn main() {
    let xs = [1]
    print("{xs[-1]}")
}
```

```text
cute: index -1 is outside a list of 1
```

A string index and a `QByteArray` index behave the same way. Only the `!`
message names the file and line.

## Lists

```cute
fn main() {
    var xs = [3, 1, 2]
    xs.sort(|a, b| {
        xs.append(1)
        a < b
    })
}
```

```text
cute: a list changed while it was being sorted
```

`removeFirst` and `removeLast` on an empty list stop, as does a filter that
changes its list. A range that ends at the largest `Int` with `..=` stops too.

## Deleted objects

```cute
object Item: QObject {
    prop n: Int = 1
}

object H: QObject {
    var list: [owned Item] = []

    fn run() {
        list.append(Item())
        let x = list[0]
        list.clear()
        print("{x.n}")
    }
}

fn main() {
    H().run()
}
```

```text
cute: used a borrowed object that was already deleted
```

Related messages: `used a child object that was already deleted`, `used an
object that is being deleted`, `gave away an object that something else already
keeps and deletes`, `called a function value that was never set`, and `used a
field of an object that is being deleted, after the object let go of it`. For
items that are not QObjects also `this would delete the item whose method is
running` and `a paint method cannot change which items there are`.

## Other checks

| Message begins | When |
|----------------|------|
| `` `split` needs a separator that is not empty `` | `QByteArray.split` with an empty separator |
| `` a number format is one of `e`, `E`, ... `` | `String.number` with another letter |
| `a picture goes away while a painter is painting on it` | a painted picture dies, is reassigned or reloaded |
| `two coroutines wait in `next` of one stream` | two waiters on a stream |
| `a background job needs an application object` | a job without one, or started off the main thread |
| `` the limit of a `Sink` must be at least 1 `` | `setLimit(0)` |
| `` `self` of a class was used as a value before `init` finished or in `deinit` `` | as named |

The texts are in `runtime/cute`.

## `--checked` builds

`cutec compile --checked`, or `-DCUTE_CHECKED=ON`, adds two checks.

An `Int` given to a Qt `int` or a sized integer must fit:

```cute
fn main() {
    let n = 5000000000
    let small: Int32 = n
    print("{small}")
}
```

In a checked build this stops with
``cute: an `Int` does not fit the integer type Qt expects``; without it the value is
cut.

Class instances that are still alive when `main` returns are named:

```cute
class Node {
    var other: Node? = null
}

fn main() {
    let a = Node()
    let b = Node()
    a.other = b
    b.other = a
    print("end")
}
```

A checked build prints `end` and then on standard error
``cute: 2 of `Node` never freed; closures or fields may hold each other``.

## In tests

`assert stops("text") { }` tests that a block stops the program: see
[Testing](../reference/23-testing.md). QML errors are different: see
[QML](../reference/22-qml.md).
