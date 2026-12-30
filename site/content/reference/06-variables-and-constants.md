---
title: Variables and constants
summary: let and var, scopes, what can be changed, and top-level constants.
---

## `let` and `var`

```text
let name = value        var name: Type = value
```

Both need a value. A `let` cannot be assigned again, and the struct, list or map
it holds cannot be changed in place. A `var` can. The type is inferred from the
value unless written.

```cute
fn main() {
    var total = 1
    total += 4
    total *= 2
    var names: [String] = []
    names.append("ada")
    let limit = 10
    print("{total} {names.size()} {limit}")
}
```

```output
10 1 10
```

```cute error
fn main() {
    let names = ["ada"]
    names.append("grace")
}
```

```text
main.cute:3:5: error: cannot change `names`: it is not declared with `var`
  3 |     names.append("grace")
    |     ^^^^^
```

An object behind a `let` can change: the name is fixed, the object is not. So a
`let` of an object or class instance allows setting its properties and calling
any of its methods.

```cute
class Counter {
    var n: Int = 0
}

fn main() {
    let c = Counter()
    c.n = 5
    print("{c.n}")
}
```

```output
5
```

Parameters and the variable of a `for` loop cannot be assigned.

```cute error
fn reset(n: Int) {
    n = 0
}
```

```text
main.cute:2:5: error: cannot change `n`: it is not declared with `var`
  2 |     n = 0
    |     ^
```

## Scopes

A block `{ }` opens a scope. A name may be declared again in an inner block,
which hides the outer one, but not twice in the same scope. A block can also
stand on its own; what it owns is destroyed at its end.

```cute
fn main() {
    let x = 1
    {
        let x = "inner"
        print(x)
    }
    print("{x}")
}
```

```output
inner
1
```

```cute error
fn main() {
    let x = 1
    let x = 2
}
```

```text
main.cute:3:9: error: `x` is already declared in this scope
  3 |     let x = 2
    |         ^
```

## Constants

```text
let name: Type = value            // at the top level
private let name: Type = value    // visible to its module only
```

A constant always states its type. Its value is a number, string, list, map,
set, struct, enum or Qt value type: nothing that holds a QObject, a class
instance or a function. The value may call functions and name other constants,
in any order and from any file of the module, and is computed the first time it
is read. A constant cannot be assigned or changed; `var copy = name` makes a
copy that can. A constant cannot be used as a `match` pattern.

```cute
let title: String = "Ledger"
let columns: [String] = ["Date", "Payee", "Amount"]
private let width: Int = columns.size() * unit
private let unit: Int = 120

fn main() {
    var copy = columns
    copy.append("Note")
    print("{title} {width} {copy.size()} {columns.size()}")
}
```

```output
Ledger 360 4 3
```

```cute error
let limits: [Int] = [1]

fn main() {
    limits.append(2)
}
```

```text
main.cute:4:5: error: cannot change `limits`: it is a constant
  4 |     limits.append(2)
    |     ^^^^^^
```

A constant that needs itself, directly or through a function, is an error. The
check follows names, so it can refuse a function that only looks as if it led
back.

```cute error
let first: Int = second + 1
let second: Int = first
```

```text
main.cute:1:5: error: the constant `first` needs itself: first uses second uses first
  1 | let first: Int = second + 1
    |     ^^^^^
```

There are no top-level variables.

```cute error
var hits: Int = 0
```

```text
main.cute:1:1: error: a variable cannot be declared outside a function; a constant is `let name: T = value`
  1 | var hits: Int = 0
    | ^^^
```

## Changing values inside containers

Assignment reaches through fields and indices and changes the value where it is,
provided the root is a `var`, a field or a property.

```cute
struct Item {
    done: Bool = false
}

fn main() {
    var items = [Item()]
    items[0].done = true
    var named: [String: Item] = ["a": Item()]
    named["a"]!.done = true
    print("{items[0].done} {named["a"]!.done}")
}
```

```output
true true
```

A map entry may be missing, so `m[k]` needs `!` before a field or a method. See
[Collections](../reference/16-collections.md).
