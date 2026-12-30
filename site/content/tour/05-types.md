---
title: Structs, enums and match
summary: Plain values with fields and methods, and a match that must cover every case.
---

A `struct` is a value: assigning it copies it. An `enum` is one of several
cases, and a case may carry data. `match` takes a value apart and the compiler
requires every case to be handled.

```cute
struct Task {
    title: String
    done: Bool = false

    fn label() -> String {
        if done { "[x] {title}" } else { "[ ] {title}" }
    }
}

enum Due {
    Today
    InDays(n: Int)
    Never
}

fn describe(due: Due) -> String {
    match due {
        Due.Today => "today"
        Due.InDays(n) => "in {n} days"
        Due.Never => "no date"
    }
}

fn main() {
    let t = Task(title: "buy milk")
    print(t.label())
    print(describe(Due.InDays(3)))
    print(describe(Due.Never))
}
```

```output
[ ] buy milk
in 3 days
no date
```

Leave out a case and the program is refused:

```cute error
enum Due {
    Today
    Never
}

fn main() {
    let due = Due.Today
    match due {
        Due.Today => print("today")
    }
}
```

```text
main.cute:8:11: error: match is not exhaustive: missing `Never`
  8 |     match due {
    |           ^^^
```

## Exercise

Add a case `Overdue` and describe it as `late`.

```cute
enum Due {
    Today
    InDays(n: Int)
    Never
    Overdue
}

fn describe(due: Due) -> String {
    match due {
        Due.Today => "today"
        Due.InDays(n) => "in {n} days"
        Due.Never => "no date"
        Due.Overdue => "late"
    }
}

fn main() {
    print(describe(Due.Overdue))
}
```

```output
late
```
