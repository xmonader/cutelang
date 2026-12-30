---
title: Enums and match
summary: Enum declarations, constructing cases, patterns and exhaustiveness.
---

## Declaring an enum

```text
enum Name { Case, Case(field: Type, ...), Case(Type) }
```

Cases are separated by commas or line ends. A case may carry values. A value
without a field name is allowed. An enum needs at least one case, takes no type
parameters, has no methods and no numeric values, and cannot contain itself
except through a list or a `class`.

```cute
enum Shape {
    Square(side: Int)
    Rect(w: Int, h: Int)
    Tagged(String)
    Empty
}

fn area(s: Shape) -> Int {
    match s {
        Square(side) => side * side
        Rect(w, h) => w * h
        Tagged(_) => 0
        Empty => 0
    }
}

fn main() {
    let shapes = [Shape.Square(3), Shape.Rect(w: 2, h: 5), Shape.Tagged("x"), Shape.Empty]
    for s in shapes {
        print("{area(s)}")
    }
    print("{Shape.Empty == Shape.Empty} {Shape.Square(1) == Shape.Square(2)}")
}
```

```output
9
10
0
0
true false
```

A case is made with `Type.Case` or `Type.Case(values)`. Outside a pattern the
type name is required. Two values are equal when they have the same case and
equal values. Enums have no order and cannot be put into a string.

```cute error
enum Color {
    Red
    Green
}

fn main() {
    let c: Color = Red
}
```

```text
main.cute:7:20: error: undefined name `Red`
  7 |     let c: Color = Red
    |                    ^^^
```

```cute error
enum Color {
    Red
    fn hex() -> String { "f00" }
}
```

```text
main.cute:3:5: error: an `enum` has no methods: write a function that takes it, `fn name(value: E)`
  3 |     fn hex() -> String { "f00" }
    |     ^^
```

## `match`

```text
match value {
    pattern => expression or statement
    ...
}
```

Arms are tried from the top, and the first that fits runs. Each arm is on its own
line or ends with a comma. The body is one expression or statement, or a block;
`return`, `break` and assignments are allowed. `match` is an expression, and
then every arm gives a value of one type.

## Patterns

| Pattern | Matches |
|---------|---------|
| `_` | anything |
| `name` | anything, and binds it to `name` |
| `3`, `-1`, `2.5` | that number |
| `"text"` | that string; a pattern cannot interpolate |
| `true`, `false` | that `Bool` |
| `null` | a missing value |
| `Case`, `Type.Case` | that enum case |
| `Case(p, q)` | the case with values that match `p` and `q` |
| `Ok(p)`, `Err(p)` | a `Result` |

Patterns nest, as in `Err(ConfigError.Missing(key))`. There are no guards, no
alternatives with `|` and no range patterns.

```cute
enum Event {
    Key(code: Int, text: String)
    Quit
}

fn name(e: Event?) -> String {
    match e {
        null => "nothing"
        Key(27, _) => "escape"
        Key(_, text) => text
        Quit => "quit"
    }
}

fn main() {
    print(name(null))
    print(name(Event.Key(27, "")))
    print(name(Event.Key(65, "A")))
    print(name(Event.Quit))
    var n = 2
    match n {
        2 => n += 1
        other => print("{other}")
    }
    print("{n}")
}
```

```output
nothing
escape
A
quit
3
```

## Exhaustiveness

The arms must cover every value. An enum needs each case or `_`, a `Bool` needs
both values, and numbers and strings need `_` or a name.

```cute error
enum Shape {
    Square(side: Int)
    Empty
}

fn area(s: Shape) -> Int {
    match s {
        Square(side) => side * side
    }
}
```

```text
main.cute:7:11: error: match is not exhaustive: missing `Empty`
  7 |     match s {
    |           ^
```

```cute error
fn main() {
    match 1 {
        1 => print("one")
    }
}
```

```text
main.cute:2:11: error: match is not exhaustive: missing `_`
  2 |     match 1 {
    |           ^
```

An arm whose values an earlier arm already matches is an error: one after an arm
that takes everything, or one that repeats a literal or a case.

```cute error
fn main() {
    match 3 {
        _ => print("any")
        3 => print("three")
    }
}
```

```text
main.cute:4:9: error: this arm never runs: an earlier one matches the same values
  4 |         3 => print("three")
    |         ^
```

## Names bound after `null`

A `null` arm does not narrow the type of a later name: `v` below is still
`Int?`.

```cute error
fn main() {
    let q: Int? = 3
    match q {
        null => print("none")
        v => print("{v}")
    }
}
```

```text
main.cute:5:22: error: `v` may be null
  5 |         v => print("{v}")
    |                      ^
```

Use `if let` for that.
