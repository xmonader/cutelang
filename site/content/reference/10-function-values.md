---
title: Function values and closures
summary: Function types, local and stored closures, what a closure captures and the cycle rule.
---

## Function types

```text
fn(Int, String) -> Bool       two parameters, Bool result
fn()                          no parameters, no result
fn(Int) -> Int?               the result is nullable
(fn(Int) -> Int)?             the function value is nullable
async fn(String) -> Int       calling it gives something to await
[fn(Int) -> Int]              a list of them
```

`->` groups to the right. The parameters of a function type have no names,
defaults or attributes and cannot be `owned`.

## Closure syntax

```text
|a, b| expr        |a: Int| { statements }        || expr
```

A closure takes the types of its parameters from the expected type, or they are
written.

```cute error
fn main() {
    let f = |x| x + 1
}
```

```text
main.cute:2:14: error: write the type of `x`
  2 |     let f = |x| x + 1
    |              ^
```

## Local and stored closures

The place a closure goes to decides its kind.

| Kind | Where | What it can do |
|------|-------|----------------|
| local | a `let` without a type, or a parameter without `@stored` | refers to the variables around it, may change a `var`; cannot be kept |
| stored | a variable, field, list, map or struct with a function type, a `return`, or a `@stored` parameter | holds its own copy of what it uses |

```cute
fn apply(f: fn(Int) -> Int, x: Int) -> Int {
    f(x)
}

fn main() {
    var total = 0
    let add = |x: Int| total += x
    add(2)
    add(5)
    print("{total}")

    let base = 10
    let keep: fn(Int) -> Int = |x| x + base
    print("{apply(keep, 1)}")
}
```

```output
7
11
```

A stored closure cannot capture a `var`: copy it into a `let` first.

```cute error
fn counter() -> fn() -> Int {
    var n = 0
    return || n
}
```

```text
main.cute:3:15: error: closure captures `n`, which is a `var`; copy it into a `let` first
  3 |     return || n
    |               ^
```

A list cannot hold local closures. Write the type of the list.

```cute
fn main() {
    let ops: [fn(Int) -> Int] = [|x| x + 1, |x| x * 2]
    for op in ops {
        print("{op(10)}")
    }
}
```

```output
11
20
```

```cute error
fn main() {
    let add = |x: Int| x + 1
    let all = [add]
}
```

```text
main.cute:3:16: error: a list cannot hold closures
  3 |     let all = [add]
    |                ^^^
```

## `@stored` parameters

A function parameter may be called or passed on to another such parameter. To
keep it, mark it `@stored`. Every function parameter of an `async fn` must be
`@stored`.

```cute
class Button {
    var action: (fn())? = null

    fn set(@stored f: fn()) {
        action = f
    }

    fn press() {
        if let f = action { f() }
    }
}

fn main() {
    let b = Button()
    let word = "pressed"
    b.set(|| print(word))
    b.press()
}
```

```output
pressed
```

```cute error
fn keep(f: fn() -> Int) -> fn() -> Int {
    f
}
```

```text
main.cute:2:5: error: `f` is only valid during this call; mark the parameter `@stored` to keep it
  2 |     f
    |     ^
```

## What a stored closure holds

| It uses | It holds | When the object is gone at a call |
|---------|----------|-----------------------------------|
| a number, `String`, struct, enum, list, map, set | a copy | |
| a `var` local | refused | |
| an instance of a `class` | the instance, which it keeps alive | |
| a `weak C?` of a class | a weak reference | reads as `null` |
| `self` of an `object` | a checked reference | stops with a message |
| `self` of a `class` | a weak reference | stops with a message |
| `self` of a `struct` | refused | |
| a borrowed or `owned` object | a checked reference; ownership does not move | stops with a message |
| a nullable or `weak` object | a weak reference | reads as `null` |
| a function value | a copy | by its own rules |
| a local closure | refused | |

A stored closure never owns an object and never keeps `self` alive. To keep a
class instance alive on purpose, write `let me = self` and use `me`. `self` of a
class cannot be used this way in `init`, `deinit` or a field default.

## Functions and methods as values

The name of a function or method is a value where a function type is expected,
and after `let f = name`. `repo.save` holds `repo` as `|x| repo.save(x)` would.
Default arguments are not part of the value, and names cannot be used to pass
arguments to it. A generic function is a value when the expected type fixes all
its type arguments.

```cute
fn square(x: Int) -> Int { x * x }

fn twice<T>(x: T) -> [T] { [x, x] }

fn main() {
    let f = square
    print("{f(3)} {[1, 2].map(square).size()}")
    let g: fn(Int) -> [Int] = twice
    print("{g(1).size()}")
}
```

```output
9 2
2
```

```cute error
fn square(x: Int) -> Int { x * x }

fn main() {
    let f = square
    print("{f(x: 3)}")
}
```

```text
main.cute:5:15: error: `f` has no parameter `x`
  5 |     print("{f(x: 3)}")
    |               ^
```

## Calling and comparing

A value in a field, list or map is called like a function. `x.name(...)` looks
for a method first. A nullable one needs `if let` or `!`. A callback may clear
or replace the field that holds it while it runs. Function values cannot be
compared, hashed or put into a set or a map key, and a `prop` or a signal cannot
carry one.

```cute error
fn main() {
    let f: fn(Int) -> Int = |x| x
    let same = f == f
}
```

```text
main.cute:3:16: error: values of `fn(Int) -> Int` cannot be compared
  3 |     let same = f == f
    |                ^^^^^^
```

## Cycles

A stored closure that keeps a class instance `x` and is stored into a field of
`x` would keep it alive forever, which is an error when it can be seen in one
function. Capture a `weak` reference: `let w: weak C? = x`.

```cute error
class Node {
    var action: (fn())? = null
}

fn main() {
    let a = Node()
    a.action = || print("{a == a}")
}
```

```text
main.cute:7:16: error: `a.action` would keep `a` alive forever; capture a `weak` reference
  7 |     a.action = || print("{a == a}")
    |                ^^^^^^^^^^^^^^^^^^^^
```

Cycles that go through a list, a method that stores its parameter or several
functions are not found, and leak. A `--checked` build names what is left at
exit: see [Run-time checks](../reference/26-run-time-checks.md).
