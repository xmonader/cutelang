---
title: Functions
summary: Declaration, results, default and named arguments, main, and what there is no overloading of.
---

## Declaration

```text
fn name(a: T, b: U = default) -> R { body }
async fn name(...) -> R { body }
private fn name(...) { body }
```

Parameters state their types. Without `-> R` the function has no result. The
value of the body is the result, and `return` leaves early. Functions of a
module see each other in any order and may call themselves.

```cute
fn gcd(a: Int, b: Int) -> Int {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn report(value: Int) {
    print("gcd {value}")
}

fn main() {
    report(gcd(84, 36))
}
```

```output
gcd 12
```

A function cannot be declared inside another one. Use a closure.

```cute error
fn main() {
    fn helper() {}
}
```

```text
main.cute:2:5: error: expected an expression, found `fn`
  2 |     fn helper() {}
    |     ^^
```

## Default and named arguments

A parameter with a default may be left out. Parameters without a default cannot
follow one with a default. An argument can be named, and after a named argument
all others are named. A default is evaluated at the call.

```cute
fn pad(n: Int, width: Int = 4, mark: String = ".") -> String {
    "{n}".rightJustified(width, QChar(46, 0)) + mark
}

fn main() {
    print(pad(7))
    print(pad(7, 2))
    print(pad(7, mark: "!"))
    print(pad(width: 3, n: 1))
}
```

```output
...7.
.7.
...7!
..1.
```

```cute error
fn f(a: Int = 1, b: Int) {}
```

```text
main.cute:1:18: error: a parameter without a default cannot follow one with a default
  1 | fn f(a: Int = 1, b: Int) {}
    |                  ^
```

```cute error
fn f(a: Int, b: Int) {}

fn main() {
    f(a: 1, 2)
}
```

```text
main.cute:4:13: error: positional argument after a named one
  4 |     f(a: 1, 2)
    |             ^
```

```cute error
fn f(a: Int) {}

fn main() {
    f(1, 2)
}
```

```text
main.cute:4:10: error: `f` takes 1 argument, but 2 were given
  4 |     f(1, 2)
    |          ^
```

## No overloading

A module has one function of a name, and a type has one method of a name. Use
default arguments or different names. Qt functions keep their overloads, and
the argument types pick one.

```cute error
fn show(x: Int) {}
fn show(x: String) {}
```

```text
main.cute:2:4: error: `show` is already declared
  2 | fn show(x: String) {}
    |    ^^^^
```

A function cannot be named `print`, `sleep`, `abs`, `min`, `max`, `Ok`, `Err`,
`Int` or `Float`.

## Parameters

Parameters cannot be assigned or changed in place. A struct, list or map passed
in is the callee's own value. An object parameter is borrowed for the call: see
[Ownership](../reference/14-ownership.md). `owned T` takes ownership. A
function-typed parameter may only be called unless it is `@stored`: see
[Function values](../reference/10-function-values.md).

## The `main` function

`main` returns nothing or `Int`, and the `Int` is the exit code. It may take the
arguments as `args: [String]`, of which the first is the program. It may be
`async`. It cannot have type parameters.

```cute
fn main(args: [String]) -> Int {
    print("{args.size()}")
    0
}
```

```output
1
```

```cute error
fn main() -> String {
    "no"
}
```

```text
main.cute:1:4: error: `main` returns nothing or `Int`
  1 | fn main() -> String {
    |    ^^^^
```

A module without `main` is accepted by `cutec check`. A program needs one to
link.

## `extern` and Qt functions

A function without a body is declared by bindings. Free Qt functions whose names
start with `q`, such as `qgetenv`, `qMax` or `qSqrt`, are called as in C++. A
function of the program with the same name wins. See
[Qt and C++](../reference/24-qt-and-cpp.md).
