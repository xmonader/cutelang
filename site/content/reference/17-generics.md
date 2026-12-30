---
title: Generics
summary: Generic functions and classes, type inference, constraints and limits.
---

## Where type parameters go

A function of the program, also a `test fn`, and a `class` can have type
parameters. A method, `main`, an `extern` function, a `struct`, an `enum` and an
`object` cannot. A type parameter starts with a capital and is not the name of a
type.

```cute
fn first<T>(xs: [T]) -> T? { xs.first() }

class Box<T> {
    var item: T
    init(item: T) { self.item = item }
    fn get() -> T { item }
}

fn main() {
    print(first(["Ada", "Grace"]) ?? "none")
    let a = Box(2.5)
    let b = Box<Int>(item: 3)
    print("{a.get()} {b.get()} {first<Int>([]) == null}")
}
```

```output
Ada
2.5 3 true
```

```cute error
class C {
    fn f<T>(x: T) {}
}
```

```text
main.cute:2:10: error: a method cannot have type parameters; write a function outside the type
  2 |     fn f<T>(x: T) {}
    |          ^
```

```cute error
struct Pair<T> {
    a: T
}
```

```text
main.cute:1:8: error: structs cannot be generic; use a `class`
  1 | struct Pair<T> {
    |        ^^^^
```

## Type arguments

They are all written, `name<Int, String>(...)`, or all inferred. The compiler
takes them from the arguments that are not closures, then from the results of
closures whose parameter types are known by then, then from the type that the
result must have. An owned object counts as borrowed, sized numbers as `Int`,
`Float32` as `Float`, and `[]` and `null` say nothing.

```cute
fn convert<A, B>(xs: [A], f: fn(A) -> B) -> [B] { xs.map(f) }

fn empty<T>() -> [T] { [] }

fn main() {
    let texts = convert([1, 2], |x| "{x}")
    print(texts.join("+"))
    let names: [String] = empty()
    print("{names.size()}")
}
```

```output
1+2
0
```

```cute error
fn pick<T>(a: T, b: T) -> T { a }

fn main() {
    pick(1, "a")
}
```

```text
main.cute:4:13: error: `T` is `Int` from argument 1 and `String` from argument 2
  4 |     pick(1, "a")
    |             ^^^
```

```cute error
fn make<T>() -> Int { 1 }

fn main() {
    make()
}
```

```text
main.cute:4:5: error: cannot infer `T`; write `make<...>()` with the type
  4 |     make()
    |     ^^^^
```

## Constraints

Without one, a `T` can only be passed on, returned and kept in variables,
lists, map values, `Result` and generic classes.

| Constraint | Allows | Types that have it |
|------------|--------|--------------------|
| `Equatable` | `==` `!=` `contains` `indexOf` `removeAll` | every type `==` works on |
| `Comparable` (includes `Equatable`) | `<` `<=` `>` `>=` `sorted()` | numbers, `String`, ordered Qt types |
| `Hashable` (includes `Equatable`) | `Set<T>`, map keys | every type that can be a key |
| `Printable` | `"{x}"` | numbers, `Bool`, `String` |

Several are joined with `+`. An [interface](../reference/18-interfaces.md) is a
constraint too. A type of the program cannot declare itself `Comparable` or
`Printable`, and arithmetic on `T` is an error. A generic body is checked once,
with `T` unknown, and calls are checked against the constraints.

```cute
fn largest<T: Comparable + Printable>(xs: [T]) {
    var best = xs[0]
    for x in xs {
        if x > best { best = x }
    }
    print("largest {best}")
}

fn main() {
    largest([3, 9, 4])
    largest(["pear", "apple"])
}
```

```output
largest 9
largest pear
```

```cute error
fn add<T>(a: T, b: T) -> T {
    a + b
}
```

```text
main.cute:2:5: error: `+` does not work on `T` and `T`
  2 |     a + b
    |     ^^^^^
```

```cute error
struct P {
    x: Int
}

fn big<T: Comparable>(a: T, b: T) -> T { if a > b { a } else { b } }

fn main() {
    big(P(1), P(2))
}
```

```text
main.cute:8:5: error: `big` needs `T: Comparable`, and `P` is not
  8 |     big(P(1), P(2))
    |     ^^^
```

## Generic classes

A class parameter takes no constraint. The compiler finds what each member does
with it and checks that where an instance is made, for the members the program
uses.

```cute error
class Show<T> {
    var v: T
    init(v: T) { self.v = v }
    fn text() -> String { "{v}" }
}

struct Q {
    n: Int
}

fn main() {
    let s = Show(v: Q(3))
    print(s.text())
}
```

```text
main.cute:12:13: error: `Show<Q>` needs `Q` to be `Printable`, because `Show.text` puts `v` into a string
  12 |     let s = Show(v: Q(3))
     |             ^^^^
```

A generic function that uses such a class with its own `T` needs the matching
constraint.

## What `T` can be

Any type a variable can have, except `Unit`, a closure, an owned object, or a
list or map that owns objects. An object given as `T` is borrowed and checked at
run time. When `T` is nullable, `T?` is the same type, so a null `T` and "no
value" cannot be told apart, and `!` stops on either. An `async` generic
function cannot be given an object that is not a QObject, or a container of
objects. A default value cannot name a type parameter and must fit every `T`. A
function cannot call itself with a larger type.
