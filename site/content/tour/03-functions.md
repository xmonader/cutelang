---
title: Functions and closures
summary: Typed parameters, default values, and functions passed as values.
---

Parameters have types, and the result type follows `->`. The last expression of
the body is the result, so `return` is only for leaving early. A parameter with a
default may be left out by the caller.

A closure is written `|a, b| expression`. A function that accepts one declares
its parameter with a function type such as `fn(Int) -> Bool`.

```cute
fn add(a: Int, b: Int = 10) -> Int {
    a + b
}

fn countIf(values: [Int], keep: fn(Int) -> Bool) -> Int {
    var n = 0
    for v in values {
        if keep(v) {
            n += 1
        }
    }
    n
}

fn main() {
    print("{add(1, 2)} {add(5)}")
    let limit = 3
    print("{countIf([1, 4, 2, 8], |v| v > limit)} values above {limit}")
}
```

```output
3 15
2 values above 3
```

## Exercise

Write `shout`, which returns its text in upper case with an exclamation mark.

```cute
fn shout(text: String) -> String {
    text.toUpper() + "!"
}

fn main() {
    print(shout("buy milk"))
}
```

```output
BUY MILK!
```
