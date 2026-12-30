---
title: Errors as values
summary: Result, the ? operator, and a fallback with else.
---

A function that can fail returns `Result<T, E>`: either `Ok` with a value or
`Err` with a reason. `?` after a call returns the error to the caller at once.
`else { ... }` gives a fallback value. There are no exceptions.

```cute
enum ParseError {
    Empty
    NotANumber(text: String)
}

fn parseCount(text: String) -> Result<Int, ParseError> {
    if text.isEmpty() {
        return Err(ParseError.Empty)
    }
    if let n = text.toInt() {
        return Ok(n)
    }
    Err(ParseError.NotANumber(text))
}

fn total(a: String, b: String) -> Result<Int, ParseError> {
    Ok(parseCount(a)? + parseCount(b)?)
}

fn show(r: Result<Int, ParseError>) {
    match r {
        Ok(n) => print("total {n}")
        Err(ParseError.Empty) => print("empty input")
        Err(ParseError.NotANumber(text)) => print("not a number: {text}")
    }
}

fn main() {
    show(total("2", "40"))
    show(total("2", "forty"))
    let fallback = parseCount("") else { 0 }
    print("{fallback}")
}
```

```output
total 42
not a number: forty
0
```

## Exercise

Write `half`, which fails with a message when the number is odd.

```cute
fn half(n: Int) -> Result<Int, String> {
    if n % 2 != 0 {
        return Err("{n} is odd")
    }
    Ok(n / 2)
}

fn main() {
    match half(7) {
        Ok(h) => print("{h}")
        Err(why) => print(why)
    }
}
```

```output
7 is odd
```
