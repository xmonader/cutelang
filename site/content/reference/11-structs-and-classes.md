---
title: Structs and classes
summary: Value types and reference-counted types, their fields, methods, construction and limits.
---

## Which to use

| | `struct` | `class` | `object` |
|---|---|---|---|
| Passed as | a copy | a shared reference | a reference |
| Freed | with the variable | when the last reference goes | by its owner |
| `init` | no | yes | yes |
| `deinit` | no | yes | yes |
| Base type | interfaces only | interfaces only | a Qt or Cute base, then interfaces |
| Generic | no | yes | no |
| `prop`, `signal` | no | no | yes |

`object` is in [Objects, properties and signals](../reference/12-objects-and-signals.md).

## Structs

```text
struct Name { field: Type = default  fn method() -> R { } }
```

A field may omit `var`. Fields may share a line, separated by commas. A struct
is built from its fields, by position or by name. Fields without a default must
be given. Assigning a struct copies it. A struct can be generic only as a
`class`.

```cute
struct Point {
    x: Int
    y: Int = 0

    fn manhattan() -> Int { abs(x) + abs(y) }
    fn moved(dx: Int) -> Point { Point(x + dx, y) }
}

fn main() {
    let a = Point(3, -4)
    let b = a.moved(1)
    var c = b
    c.y = 0
    print("{a.manhattan()} {b.x} {b.y} {c.y}")
    print("{Point(1) == Point(x: 1, y: 0)}")
}
```

```output
7 4 -4 0
true
```

A method that assigns to a field, or calls one that does, changes the value and
can be called only on a `var`, a field or a list element.

```cute error
struct Counter {
    n: Int = 0
    fn bump() { n += 1 }
}

fn main() {
    let c = Counter()
    c.bump()
}
```

```text
main.cute:8:5: error: cannot change `c`: it is not declared with `var`
  8 |     c.bump()
    |     ^
```

A struct cannot hold itself except through a list or a `class`, cannot own an
object, and cannot have an `async fn`.

```cute error
struct Node {
    next: Node? = null
}
```

```text
main.cute:1:8: error: `Node` contains itself; use a `class` or a list to break the cycle
  1 | struct Node {
    |        ^^^^
```

A method that changes a struct can change something outside it: write through an
object, call a function value or emit a signal. It then works on a copy, which
is put back into the same place when it returns. A change that the program makes
to that place meanwhile is replaced. If the index, key or object is gone by
then, the program stops.

## Classes

```text
class Name<T> { var field: T  init(...) { }  fn method() { }  deinit { } }
```

A class instance is shared and reference counted. Fields are declared with
`var` or `let`. Without `init`, a class is built with `Name()`. `==` is identity.

```cute
class Account {
    var balance: Int = 0
    let owner: String

    init(owner: String) {
        self.owner = owner
    }

    fn deposit(n: Int) {
        balance += n
    }

    deinit { print("closed {owner}") }
}

fn main() {
    let a = Account("Ada")
    let b = a
    b.deposit(5)
    print("{a.balance} {a == b}")
}
```

```output
5 true
closed Ada
```

A field of a type with no zero value (a class, struct, enum, object or
`Result`) and no default must be set by `init` on every path. Until then it
cannot be read, and methods of the type cannot be called.

```cute error
struct Limits {
    max: Int = 10
}

class Box {
    var limits: Limits

    init() {
        print("start")
    }
}
```

```text
main.cute:6:9: error: `limits` has no default and `init` does not set it
  6 |     var limits: Limits
    |         ^^^^^^
```

A class cannot extend another class. Share behaviour through an
[interface](../reference/18-interfaces.md).

```cute error
class A {}
class B: A {}
```

```text
main.cute:2:10: error: only an `object` can have a base type, and `A` is not an interface
  2 | class B: A {}
    |          ^
```

## Members

Members are public. `private` restricts one to the declaring type, and applies
to fields and methods. `self` refers to the instance; a method may name a field
without it.

```cute error
struct Safe {
    private code: Int = 7
}

fn main() {
    print("{Safe().code}")
}
```

```text
main.cute:6:20: error: `code` is private to `Safe`
  6 |     print("{Safe().code}")
    |                    ^^^^
```

A method of an object or class may change it; there is nothing to declare. A
name is called `x.name()` and there are no static methods: write a function
outside the type.
