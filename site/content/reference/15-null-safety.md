---
title: Null safety
summary: Nullable types, ?. and ??, forced unwrapping, narrowing and Qt's null text.
---

## Nullable types

`T?` is `T` or `null`. A plain type is never `null`. A type takes one `?` only.

```cute error
fn main() {
    let x: Int = null
}
```

```text
main.cute:2:18: error: expected `Int`, found `null`
  2 |     let x: Int = null
    |                  ^^^^
```

```cute error
fn main() {
    let x: Int?? = null
}
```

```text
main.cute:2:15: error: a type can be nullable only once
  2 |     let x: Int?? = null
    |               ^^
```

A nullable value cannot be used where the value is needed.

```cute error
fn main() {
    var note: String? = null
    print(note.length())
}
```

```text
main.cute:3:11: error: `note` may be null
  3 |     print(note.length())
    |           ^^^^
main.cute:3:11: error: expected `String`, found `Int`
  3 |     print(note.length())
    |           ^^^^^^^^^^^^^
```

## Operators

| Form | Result |
|------|--------|
| `a?.b` | `b` of `a`, or `null` when `a` is `null` |
| `a ?? b` | `a`, or `b` when `a` is `null`; nullable when `b` is |
| `a!` | the value; stops the program when `a` is `null` |
| `if let x = a` | runs the block with `x`, when `a` is not `null` |
| `while let x = a` | repeats while `a` is not `null` |
| `a == null` | `Bool` |

`?.` covers only the member or call after it, so a longer chain writes it at
each step: `a?.name?.size()`. `??` binds looser than comparison.

```cute
fn main() {
    let names: [String] = []
    let first: String? = names.first()
    print("{first == null}")
    print("{first?.length() ?? 0}")
    print(first ?? "anonymous")
    if let f = first {
        print(f)
    } else {
        print("nothing")
    }
}
```

```output
true
0
anonymous
nothing
```

The compiler refuses `??` and `?.` on a value that is never `null`, and `?` on
an operand of `??` that is always `null`.

```cute error
fn main() {
    let s = "a"
    print("{s?.length()}")
}
```

```text
main.cute:3:13: error: `s` is never null; use `.`
  3 |     print("{s?.length()}")
    |             ^
```

## No narrowing

Testing `x != null` does not change the type of `x`. Use `if let`, `match` or
`!`. See [Enums and match](../reference/08-enums-and-match.md).

```cute error
fn main() {
    let x: Int? = 1
    if x != null {
        print("{x + 1}")
    }
}
```

```text
main.cute:4:17: error: `+` does not work on `Int?` and `Int`
  4 |         print("{x + 1}")
    |                 ^^^^^
```

## Forced unwrap

`a!` of `null` stops the program with a message that names the `.cute` line and
the expression.

```cute
fn main() {
    let x: Int? = null
    print("{x!}")
}
```

```text
cute: main.cute:3: `x` is null
```

`!` does not unwrap a `Result`: see [Errors](../reference/19-errors.md).

## Changing through `?.`

A call through `?.` that changes a value, as `config?.paths?.append(p)`, changes
it where it is, so it needs a `var` or a field, and does nothing when a step
finds nothing. Its arguments are not computed then. A change whose only trace
would be in a temporary, such as `list().append(x)`, is an error.

## Null and empty text

`String?` can be `null`; a `String` cannot, and a text that a program writes is
empty, never Qt's null string. Qt calls that treat null differently from empty
take `null`: the `set...` methods of `QUrl` for the authority, user info, user
name, password, host, query and fragment, the value of
`QUrlQuery.addQueryItem`, and the value of `QNetworkRequest.setRawHeader`.
