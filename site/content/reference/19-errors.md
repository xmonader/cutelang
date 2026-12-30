---
title: Errors and results
summary: Result, Ok and Err, the ? operator, else, matching and what cannot be done.
---

## `Result<T, E>`

An operation that can fail returns `Result<T, E>`. `Ok(v)` and `Err(e)` make
one; `Ok()` makes a `Result<Unit, E>`. Cute has no exceptions and no `throw`.

| Form | Does |
|------|------|
| `Ok(v)`, `Err(e)` | make a result |
| `match r { Ok(v) => .. Err(e) => .. }` | take it apart |
| `e?` | the value, or return the `Err` from the function |
| `e else { fallback }` | the value, or the fallback |
| `r.isOk()`, `r.isErr()` | ask which |
| `a == b` | equal when both `Ok` or both `Err` with equal contents |

```cute
enum ReadError {
    Missing(key: String)
    BadNumber(text: String)
}

fn port(text: String) -> Result<Int, ReadError> {
    if let n = text.toInt() {
        return Ok(n)
    }
    Err(ReadError.BadNumber(text))
}

fn load(settings: [String: String]) -> Result<Int, ReadError> {
    if let text = settings["port"] {
        return Ok(port(text)?)
    }
    Err(ReadError.Missing("port"))
}

fn show(r: Result<Int, ReadError>) {
    match r {
        Ok(p) => print("port {p}")
        Err(ReadError.Missing(key)) => print("missing {key}")
        Err(ReadError.BadNumber(text)) => print("bad {text}")
    }
}

fn main() {
    show(load(["port": "8080"]))
    show(load(["port": "no"]))
    show(load([:]))
    let fallback = load([:]) else { 80 }
    print("{fallback} {load([:]).isErr()}")
}
```

```output
port 8080
bad no
missing port
80 true
```

## `?`

`e?` needs `e` to be a `Result` and the function or closure to return a
`Result` whose error type is the same. There is no conversion between error
types. It cannot be used in a handler, where nothing could receive the error.

```cute error
fn read() -> Result<Int, String> {
    Ok(1)
}

fn main() {
    let v = read()?
}
```

```text
main.cute:6:13: error: `?` needs a function that returns a `Result`
  6 |     let v = read()?
    |             ^^^^^^^
```

```cute error
fn main() {
    let n = "4".toInt()?
}
```

```text
main.cute:2:13: error: `?` needs a `Result`, found `Int?`
  2 |     let n = "4".toInt()?
    |             ^^^^^^^^^^^
```

```cute error
object J: QObject {
    signal s()
    on s { let v = read()? }
}

fn read() -> Result<Int, String> { Ok(1) }
```

```text
main.cute:3:20: error: `?` cannot propagate out of a handler
  3 |     on s { let v = read()? }
    |                    ^^^^^^^
```

## `else`

`e else { block }` gives the `Ok` value of `e`, or runs the block and gives its
value. The block may leave with `return`. It works on a `Result` only: for a
nullable value use `??`.

```cute error
fn main() {
    let x: Int? = null
    let y = x else { 1 }
}
```

```text
main.cute:3:13: error: `else` needs a `Result`, found `Int?`
  3 |     let y = x else { 1 }
    |             ^
```

## Results that are not used

A `Result` cannot be dropped by a statement, and `!` does not unwrap one.

```cute error
fn save() -> Result<Unit, String> {
    Ok()
}

fn main() {
    save()
}
```

```text
main.cute:6:5: error: unused `Result`
  6 |     save()
    |     ^^^^^^
```

```cute error
fn read() -> Result<Int, String> { Ok(1) }

fn main() {
    let x = read()!
}
```

```text
main.cute:4:13: error: `!` does not unwrap a `Result`: take `read()` apart with `match`, or pass it on with `?`
  4 |     let x = read()!
    |             ^^^^^^
```

## Where the type of `Ok` comes from

`Ok(..)` and `Err(..)` need a known result type: from the function's result, a
type annotation or the other side of `==`.

```cute error
fn main() {
    let y = Ok(1)
}
```

```text
main.cute:2:13: error: the type of this `Ok` is not known here
  2 |     let y = Ok(1)
    |             ^^^^^
```

Failures that are bugs, such as an index out of range, do not use `Result`: they
stop the program. See [Run-time checks](../reference/26-run-time-checks.md).
