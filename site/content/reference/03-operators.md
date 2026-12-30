---
title: Operators
summary: Every operator with its precedence and the types it takes.
---

## Precedence

Highest first. All binary operators group from the left.

| Level | Operators |
|-------|-----------|
| 1 | suffixes: `.` `?.` `()` `[]` `?` `!` `as?` |
| 2 | prefixes: `-` `!` `await` `background` |
| 3 | `*` `/` `%` |
| 4 | `+` `-` |
| 5 | `..` `..=` |
| 6 | `<` `<=` `>` `>=` |
| 7 | `==` `!=` |
| 8 | `&&` |
| 9 | `\|\|` |
| 10 | `??` |
| 11 | `\|` `&` (flags) |
| 12 | `else` after an expression (see [Errors](../reference/19-errors.md)) |

Assignment (`=`, `+=`, `-=`, `*=`, `/=`) is a statement, not an operator: it has
no value.

`??` binds looser than comparison. `a ?? b == c` means `a ?? (b == c)`, so put
`a ?? b` in parentheses when you compare the result.

```cute error
fn main() {
    let count: Int? = null
    let same = count ?? 1 + 2 == 3
}
```

```text
main.cute:3:25: error: expected `Int`, found `Bool`
  3 |     let same = count ?? 1 + 2 == 3
    |                         ^^^^^^^^^^
```

```cute
fn main() {
    let count: Int? = null
    let same = (count ?? 1) + 2 == 3
    print("{same} {2 + 3 * 4} {1 < 2 && !(3 > 4)}")
}
```

```output
true 14 true
```

## Arithmetic

| Operator | Operands | Result |
|----------|----------|--------|
| `+` `-` `*` | two `Int` | `Int`, wraps on overflow |
| `/` `%` | two `Int` | `Int`; a zero divisor stops the program |
| `+` `-` `*` `/` | `Float` with `Float` or `Int` | `Float` |
| `+` | two `String` | `String` |
| `+` | two lists of one type | a new list |
| `+` `-` | two values of a Qt value type that has the operator, such as `QPoint` | that type |
| unary `-` | a number | the same kind |

The sized integers and `Float32` take part as `Int` and `Float`. `%` does not
take a `Float`. `Int` division drops the fraction and rounds toward zero.

```cute
fn main() {
    print("{7 / 2} {-7 / 2} {-7 % 2} {1 + 2.5} {7.0 / 2.0}")
    let all = [1, 2] + [3]
    print("{all.size()}")
}
```

```output
3 -3 -1 3.5 3.5
3
```

```cute error
fn main() {
    let x = 7.5 % 2.0
}
```

```text
main.cute:2:13: error: `%` does not work on `Float` and `Float`
  2 |     let x = 7.5 % 2.0
    |             ^^^^^^^^^
```

There are no bit operators on `Int`. `|` and `&` are for Qt flags, and there is
no `<<` or `>>`.

## Comparison and logic

`==` and `!=` work on values that can be compared: numbers, `Bool`, `String`,
enums, structs, lists, sets, maps, results, objects and class instances (which
compare by identity). `Int` and `Float` compare with each other. Function
values cannot be compared.

`<` `<=` `>` `>=` work on numbers, on `String` and on Qt types that C++ orders,
such as `QDate`. Enums have no order.

`&&`, `||` and `!` take `Bool`. A number is never a condition.

```cute
struct Size {
    w: Int
    h: Int
}

fn main() {
    print("{Size(w: 1, h: 2) == Size(w: 1, h: 2)} {[1, 2] != [2, 1]} {1 == 1.0}")
    print("{"apple" < "banana"}")
}
```

```output
true true true
true
```

```cute error
fn main() {
    let x = 1 < 2 < 3
}
```

```text
main.cute:2:13: error: cannot compare `Bool` with `Int`
  2 |     let x = 1 < 2 < 3
    |             ^^^^^^^^^
```

## Ranges

`a..b` runs from `a` up to and not including `b`. `a..=b` includes `b`. Both
ends are `Int`. A range is a value with `size()` and `contains(n)`, and has
`map`, `filter` and `sorted` like a list. A `..=` range that ends at the largest
`Int` stops the program.

```cute
fn main() {
    let r = 1..5
    print("{r.size()} {r.contains(5)} {(1..=5).contains(5)}")
}
```

```output
4 false true
```

## Flags

`|` combines and `&` masks values of one Qt enum that C++ declares as flags.
`+` on flags is refused.

```cute
import Qt.Core

fn main() {
    let align = Qt.AlignLeft | Qt.AlignTop
    print("{align.testFlag(Qt.AlignTop)}")
}
```

```output
true
```

```cute error
import Qt.Core

fn main() {
    let align = Qt.AlignLeft + Qt.AlignTop
}
```

```text
main.cute:4:17: error: combine flags with `|`, not `+`
  4 |     let align = Qt.AlignLeft + Qt.AlignTop
    |                 ^^^^^^^^^^^^^^^^^^^^^^^^^^
```

A Qt enum next to an `Int` under `+ - * / %` counts as an `Int`, so a model role
can be written `Qt.UserRole + 1`.

## Null and result operators

`?.`, `??` and `!` are in [Null safety](../reference/15-null-safety.md). The
postfix `?` and `else` are in [Errors](../reference/19-errors.md). `as?` is in
[Qt and C++](../reference/24-qt-and-cpp.md). `await` and `background` are in
[Async and background work](../reference/20-async-and-background.md).

## Assignment

`x = e` stores a value. `x += e`, `x -= e`, `x *= e` and `x /= e` read, apply
and store. On a `prop` they call the setter, which emits the change signal when
the value differs. The target must be changeable, see
[Variables and constants](../reference/06-variables-and-constants.md).
