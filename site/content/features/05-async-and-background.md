---
title: Async and background work
summary: await on timers and signals, and jobs on other threads that are cancelled with their object.
---

## Waiting on the event loop

`async fn` compiles to a C++20 coroutine on QCoro. `await sleep(ms)` waits for a
time and `await obj.signal` for a signal, while the window stays responsive.
When the object whose method is waiting is deleted, the code after `await` does
not run. Programs with `async fn` link `QCoro::Core`.

```cute
async fn fetchLater(name: String, ms: Int) -> String {
    await sleep(ms)
    "{name} ready"
}

async fn main() {
    let text = await fetchLater("first", 20)
    print(text)
}
```

```output
first ready
```

Using the result of an async call without `await` does not compile:

```cute error
async fn fetchLater(name: String) -> String {
    await sleep(1)
    name
}

async fn main() {
    let text: String = fetchLater("a")
    print(text)
}
```

```text
main.cute:7:24: error: expected `String`, found `un-awaited String`
  7 |     let text: String = fetchLater("a")
    |                        ^^^^^^^^^^^^^^^
```

## Background jobs

`background f(x)` runs a call on another thread. `await job` gives the result,
or `null` if the job was cancelled. A function that takes a `Sink<T>` as its
last parameter sends pieces while it runs. Only values that can cross a thread
go in and come out: numbers, text, lists, maps and structs of those.

```cute
fn sumTo(n: Int) -> Int {
    var total = 0
    for i in 1..=n {
        total += i
    }
    total
}

fn numbers(count: Int, out: Sink<Int>) {
    for i in 0..count {
        if !out.send(i) {
            return
        }
    }
}

async fn main() {
    let job = background sumTo(100)
    print("sum: {(await job) ?? -1}")

    let stream = background numbers(5)
    var total = 0
    while let batch = await stream.next() {
        for x in batch {
            total += x
        }
    }
    print("streamed total: {total}")
}
```

```output
sum: 5050
streamed total: 10
```

Starting a job and dropping the handle would cancel it at once, so the compiler
asks you to keep or await it.

```cute error
fn sumTo(n: Int) -> Int {
    n * (n + 1) / 2
}

async fn main() {
    background sumTo(10)
}
```

```text
main.cute:6:5: error: this job is cancelled at once: keep the handle or `await` it
  6 |     background sumTo(10)
    |     ^^^^^^^^^^^^^^^^^^^^
```

Code that uses Qt threads itself (`QThread`, `moveToThread`) has to say so with
`@unchecked`, because nothing checks what those threads touch.
