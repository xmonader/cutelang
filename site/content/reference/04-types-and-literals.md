---
title: Types and literals
summary: Built-in types, their C++ forms, list, map and set literals, and conversions.
---

## Built-in types

| Cute | C++ | Holds |
|------|-----|-------|
| `Int` | `qint64` | signed 64-bit integer |
| `Int8` `Int16` `Int32` | `qint8` `qint16` `int` | sized signed integers |
| `UInt8` `UInt16` `UInt32` `UInt64` | `quint8` ... `quint64` | sized unsigned integers |
| `Float` | `double` | 64-bit number with a fraction |
| `Float32` | `float` | 32-bit number with a fraction |
| `Bool` | `bool` | `true` or `false` |
| `String` | `QString` | UTF-16 text |
| `[T]` | `QList<T>` | list |
| `[K: V]` | `QHash<K, V>` | hash map |
| `Set<T>` | `QSet<T>` | hash set |
| `T?` | `std::optional<T>`, or a pointer for objects | a value or `null` |
| `Result<T, E>` | `cute::Result<T, E>` | success or error |
| `fn(A) -> R` | `cute::Fn<R(A)>` | function value |

`Int` is 64-bit because Qt 6 container sizes are `qsizetype`. Every other type
of Qt comes from the bindings once its module is imported.

## Integers

`Int` arithmetic wraps around on overflow. Sized integers are for Qt calls and
storage: in arithmetic they become `Int`, and an `Int` given where a sized type
is expected is converted. A build with `--checked` stops the program when the
value does not fit. Without it the value is cut to the size of the type.

```cute
fn main() {
    let big = 9223372036854775807
    let small: Int32 = 7
    let wide: Int = small
    print("{big + 1} {small * 2} {wide}")
}
```

```output
-9223372036854775808 14 7
```

A literal that does not fit a sized type is an error:

```cute error
fn main() {
    let b: UInt8 = 300
}
```

```text
main.cute:2:20: error: 300 does not fit in `UInt8`, which goes from 0 to 255
  2 |     let b: UInt8 = 300
    |                    ^^^
```

## Floating point

`Float` follows C++ `double`. Dividing by zero gives `inf`, and printing gives
the shortest text that reads back as the same number.

```cute
fn main() {
    print("{0.1 + 0.2} {1.0 / 0.0} {100.0}")
}
```

```output
0.30000000000000004 inf 100
```

## Conversions

An `Int` becomes a `Float` where a `Float` is expected. A `Float` never becomes
an `Int` by itself: `Int(x)` cuts off the fraction and `Float(n)` goes the other
way. `Int(x)` of a value outside the range of `Int` stops the program. `String`
has `toInt()` and `toFloat()`, which give `null` when the text is not a number.

```cute
fn main() {
    let ratio: Float = 3
    print("{Int(-7.9)} {Float(3) / 2.0} {ratio}")
    print("{"42".toInt() ?? 0} {"x".toInt() == null}")
}
```

```output
-7 1.5 3
42 true
```

```cute error
fn main() {
    let x: Int = 1.5
}
```

```text
main.cute:2:18: error: expected `Int`, found `Float`; `Int(x)` converts it
  2 |     let x: Int = 1.5
    |                  ^^^
```

## Built-in functions

| Function | Does |
|----------|------|
| `print(s: String)` | writes `s` and a newline to standard output |
| `abs(n)`, `min(a, b)`, `max(a, b)` | numbers |
| `Int(x)`, `Float(x)` | conversions |
| `Ok(v)`, `Err(e)` | make a `Result` |
| `sleep(ms)` | wait, inside `async fn` |

Their names cannot be used for functions of the program.

## Collection literals

| Literal | Type |
|---------|------|
| `[1, 2, 3]` | `[Int]` |
| `["a": 1]` | `[String: Int]` |
| `[]`, `[:]` | empty list or map; the type must come from the context |
| `[1, null]` | `[Int?]` |

All elements must have one type. A `Set<T>` has no literal of its own: write
`[]` or `[1, 2]` where a `Set<T>` is expected.

```cute
fn main() {
    var seen: Set<Int> = []
    seen.insert(4)
    seen.insert(4)
    let maybe = [1, null]
    let names: [String: Int] = [:]
    print("{seen.size()} {maybe.size()} {names.size()}")
}
```

```output
1 2 0
```

```cute error
fn main() {
    let empty = []
}
```

```text
main.cute:2:9: error: cannot infer the type of `empty`; write it after the name
  2 |     let empty = []
    |         ^^^^^
```

## Type inference

A `let` or `var` without a type takes the type of its value. Parameters, fields
and constants always state theirs.
