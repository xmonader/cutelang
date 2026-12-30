---
title: Control flow
summary: if, if let, for, while, while let, break, continue, return and block values.
---

## `if`

```text
if cond { ... } else if cond { ... } else { ... }
```

The condition is a `Bool` without parentheses. The braces are required. `else`
may start the line after the closing brace. `if` is an expression: with an
`else` its value is the last expression of the branch taken.

```cute
fn main() {
    let n = 7
    let size = if n > 5 { "big" } else if n > 2 { "middle" } else { "small" }
    print(size)
}
```

```output
big
```

```cute error
fn main() {
    let x = if true { 1 }
}
```

```text
main.cute:2:13: error: `if` without `else` has no value; expected `Int`
  2 |     let x = if true { 1 }
    |             ^^^^^^^^^^^^^
```

```cute error
fn main() {
    let n = 1
    if n {
        print("yes")
    }
}
```

```text
main.cute:3:8: error: expected `Bool`, found `Int`
  3 |     if n {
    |        ^
```

## `if let`

`if let x = e { }` runs the block when the nullable `e` is not `null`, with `x`
bound to the value. It takes a name, not a pattern, and may have an `else`.

```cute
fn describe(name: String?) -> String {
    if let n = name { "name {n}" } else { "no name" }
}

fn main() {
    print(describe("Ada"))
    print(describe(null))
}
```

```output
name Ada
no name
```

```cute error
fn main() {
    let n = 1
    if let v = n {
    }
}
```

```text
main.cute:3:16: error: `if let` and `while let` need a nullable value, found `Int`
  3 |     if let v = n {
    |                ^
```

## `for`

```text
for x in iterable { ... }
```

The iterable is a list, a set, a range or a `QJsonArray`. A map is walked
through `.keys()` or `.values()`, a `QJsonObject` through `.keys()`. A `String`
cannot be iterated. `a..b` stops before `b`, `a..=b` includes it. The loop
variable cannot be assigned.

```cute
fn main() {
    for i in 0..3 {
        print("{i}")
    }
    let ages = ["Ada": 36, "Grace": 85]
    for name in ages.keys().sorted() {
        print("{name} {ages[name] ?? 0}")
    }
}
```

```output
0
1
2
Ada 36
Grace 85
```

```cute error
fn main() {
    for c in "abc" {
        print(c)
    }
}
```

```text
main.cute:2:14: error: cannot iterate over `String`
  2 |     for c in "abc" {
    |              ^^^^^
```

The order of `keys()` and `values()` of a map and of a set is not fixed.

A `for` over a list of objects goes over the elements the list had when the loop
started. See [Collections](../reference/16-collections.md).

## `while` and `while let`

`while cond { }` repeats while `cond` is true. `while let x = e { }` evaluates
the nullable `e` before every round, binds its value to `x`, and ends at `null`.

```cute
fn main() {
    var left = 3
    while left > 0 {
        left -= 1
    }
    var queue = ["a", "b"]
    while let item = queue.takeFirst() {
        print(item)
    }
    print("{left}")
}
```

```output
a
b
0
```

## `break`, `continue`, `return`

`break` leaves the innermost loop and `continue` starts its next round. Outside
a loop both are errors. `return e` leaves the function, or the closure it is
written in.

```cute
fn firstOdd(xs: [Int]) -> Int? {
    for x in xs {
        if x % 2 == 0 {
            continue
        }
        return x
    }
    null
}

fn main() {
    print("{firstOdd([2, 3, 5]) ?? 0}")
}
```

```output
3
```

```cute error
fn main() {
    break
}
```

```text
main.cute:2:5: error: `break` outside a loop
  2 |     break
    |     ^^^^^
```

## Block values

A block is an expression. Its value is its last expression, when that is not
followed by another statement. A function with a result type returns the value
of its body, so `return` is needed only to leave early.

```cute
fn main() {
    let x = {
        let a = 20
        a + 1
    }
    print("{x}")
}
```

```output
21
```

```cute error
fn sign(n: Int) -> Int {
    if n > 0 {
        return 1
    }
}
```

```text
main.cute:1:4: error: not every path returns a `Int`
  1 | fn sign(n: Int) -> Int {
    |    ^^^^
```

`match` is described in [Enums and match](../reference/08-enums-and-match.md).
