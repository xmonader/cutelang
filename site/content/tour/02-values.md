---
title: Values, text and null
summary: let, var, interpolation, and types that may be null.
---

`let` names a value that does not change, `var` names one that does. The
compiler infers the type, or you write it after a colon. The common types are
`Int`, `Float`, `Bool` and `String`, which is Qt's `QString`.

Braces inside a string put a value into the text. A type with `?` may be `null`.
`??` supplies a value for that case, and `if let` runs a block only when there
is a value.

```cute
fn main() {
    let name = "Ada"
    var count = 0
    count += 1
    print("{name} has {count} task")

    var note: String? = null
    print("note: {note ?? "none"}")
    note = "remember milk"
    if let n = note {
        print("note: {n.toUpper()}")
    }
}
```

```output
Ada has 1 task
note: none
note: REMEMBER MILK
```

Calling `note.toUpper()` while `note` may be null is a compile error:

```cute error
fn main() {
    var note: String? = null
    print(note.toUpper())
}
```

```text
main.cute:3:11: error: `note` may be null
  3 |     print(note.toUpper())
    |           ^^^^
```

## Exercise

Print the number of minutes in 2.5 hours as a whole number.

```cute
fn main() {
    let hours = 2.5
    print("{Int(hours * 60.0)} minutes")
}
```

```output
150 minutes
```
