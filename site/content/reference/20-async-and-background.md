---
title: Async and background work
summary: async fn, await, waiting for signals, background jobs, cancellation and streams.
---

## `async fn`

`async fn` may pause at `await` while the Qt event loop goes on. `await` is
allowed only directly in an `async fn`, not in a closure inside one. `await` a
call of an `async fn` to get its result. A call that is not awaited runs on its
own. A call kept in a variable can be awaited once.

```cute
async fn get(n: Int) -> Int {
    await sleep(10)
    n
}

async fn main() {
    let t = get(1)
    let u = get(2)
    print("{await u} {await t}")
}
```

```output
2 1
```

```cute error
fn f() {
    await sleep(1)
}
```

```text
main.cute:2:5: error: `await` is only allowed directly inside an `async fn`
  2 |     await sleep(1)
    |     ^^^^^^^^^^^^^^
```

```cute error
async fn g() -> Int { 1 }

async fn main() {
    let t = g()
    let a = await t
    let b = await t
}
```

```text
main.cute:6:19: error: `t` was already awaited; its result can be taken once
  6 |     let b = await t
    |                   ^
```

`sleep(ms)` waits for a time. `async` needs the QCoro library, which the build
downloads when it is not installed.

In a program with `async fn main` the generated `main` creates the application
before the body runs: a `QApplication` if the program constructs one anywhere,
else a `QGuiApplication` or `QCoreApplication`. The program ends when `main`
ends or when the application quits while `main` waits.

## Waiting for a signal

`await object.signal` waits for the next emission after the `await` starts. An
emission before that is missed, so a method that emits before it returns is
not seen. Emit from the event loop. The result is the signal's argument when it
has one; a signal with two or more arguments gives no value.

```cute
object Job: QObject {
    signal done(code: Int)

    fn start() {
        QTimer.singleShot(0, self, || done(4))
    }
}

async fn main() {
    let job = Job()
    job.start()
    let code = await job.done
    print("{code}")
}
```

```output
4
```

## When objects are deleted while waiting

An `async fn` of an `object`, or one with a borrowed QObject parameter, stops
for good at an `await` when that object was deleted meanwhile. The code after
the `await` does not run, and neither does a caller that awaits it. Its locals
are destroyed then. An `async fn` of a `class` keeps its instance alive. A
`struct` cannot have an `async fn`, and an `async fn` cannot borrow a list of
objects or an object that is not a QObject.

## Background jobs

```text
background f(x)          start a job, give its handle
await background f(x)    run it and wait for the result
```

`background` calls a function, or a method of a struct that does not change it,
on another thread. The arguments are evaluated on the calling thread and copied.

```cute
fn words(text: String) -> Int {
    text.split(" ").size()
}

fn sumTo(n: Int) -> Int {
    var total = 0
    for i in 1..=n { total += i }
    total
}

async fn main() {
    print("{await background words("a b c")}")
    let job = background sumTo(100)
    print("{(await job) ?? -1}")
    let stopped = background sumTo(10)
    stopped.cancel()
    print("{(await stopped) ?? -1}")
}
```

```output
3
5050
-1
```

The handle is `Job<R>`. `await job` gives `R?`, `null` when the job was
cancelled (for `R?` nothing is added; for a job with no result it gives whether
it ran to its end). It may be written more than once. A job is cancelled by
`cancel()`, when the last handle is dropped, when an object that the awaiting
function works on is deleted, and when the program quits. Cancelling is a
request: the job asks `cancelled()`, which is `false` outside a job. At the end
of the program jobs have two seconds to stop.

```cute error
fn sumTo(n: Int) -> Int { n }

async fn main() {
    background sumTo(10)
}
```

```text
main.cute:4:5: error: this job is cancelled at once: keep the handle or `await` it
  4 |     background sumTo(10)
    |     ^^^^^^^^^^^^^^^^^^^^
```

## Streams

A function whose last parameter is `Sink<P>` sends pieces while it runs, and the
launch leaves that argument out. `background` on it gives a `Stream<P, R>`.
`out.send(x)` waits while the queue is full (1024 pieces, `out.setLimit(n)`
changes it) and returns `false` when the job was cancelled. `await s.next()`
gives everything queued as `[P]`, or `null` when the job has ended and all was
read. `await s` gives the result and drops unread pieces. A stream is kept in a
handle, and two coroutines waiting in `next` of one stream stop the program. A
`Sink` can be passed on and captured by a local closure, never stored.

```cute
fn numbers(count: Int, out: Sink<Int>) {
    for i in 0..count {
        if !out.send(i) { return }
    }
}

async fn main() {
    let s = background numbers(5)
    var total = 0
    while let batch = await s.next() {
        for x in batch { total += x }
    }
    print("{total} {await s}")
}
```

```output
10 true
```

## What may cross

`Unit`, numbers, `Bool`, `String`, `null`, ranges, lists, sets, maps, optionals
and `Result` of these, and structs and enums of the module with such fields may
go in and come out. Objects, class instances, interface values, function values
and Qt types may not, except Qt value types that the bindings mark
`@sendable`.

```cute error
object O: QObject {}

fn f(o: O) {}

async fn main() {
    let o = O()
    await background f(o)
}
```

```text
main.cute:7:24: error: `o` cannot go to the background: a `O` belongs to the thread that made it; pass the values you need
  7 |     await background f(o)
    |                        ^
```

## What a job may do

A function runs in a job only when everything it does is known to be safe. This
is found from its body and the bodies of all it calls, and the error names the
chain.

```cute error
import Qt.Widgets

fn warn() {
    QMessageBox.information(null, "title", "text")
}

async fn main() {
    await background warn()
}
```

```text
main.cute:8:22: error: `warn` cannot run in the background: it calls `QMessageBox.information`, which is not marked safe there
  8 |     await background warn()
    |                      ^^^^^^
```

Safe are values of the types above, closures written in the job, functions,
constants and types of the module under the same rule, signals between objects
the job made, `print`, the number functions, most methods of containers and
`String`, and what the bindings mark `@background`: among them `QFile`, `QDir`,
`QFileInfo`, `QTextStream`, `QImage`, `QPainter`, the `QJson` types and
`QThread.msleep`. A job cannot start another job, use `await` or use an
unmarked part of Qt.

`@background` on a function or method checks it where it is declared. On a
`@virtual` or interface method it holds for every override. A module that uses
another can run in a job only what is marked `@background` there, and cannot
create the classes and objects of the other module or read its constants.
