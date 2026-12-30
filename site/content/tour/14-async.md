---
title: Waiting without freezing
summary: async fn and await keep the event loop running.
---

An `async fn` can pause at `await` while Qt keeps handling events. `await
sleep(ms)` waits for a time, and `await obj.signal` waits for the next emission.
Programs with `async fn` link `QCoro::Core`.

```cute
async fn fetchLater(name: String, ms: Int) -> String {
    await sleep(ms)
    "{name} ready"
}

object Job: QObject {
    signal done()

    fn start() {
        QTimer.singleShot(0, self, || done())
    }
}

async fn main() {
    print(await fetchLater("first", 20))

    let job = Job()
    job.start()
    await job.done
    print("job finished")
}
```

```output
first ready
job finished
```

For work that uses the processor, see
[background jobs](../features/05-async-and-background.md#background-jobs).

## Exercise

Call `fetchLater` twice and print both results on one line.

```cute
async fn fetchLater(name: String, ms: Int) -> String {
    await sleep(ms)
    "{name} ready"
}

async fn main() {
    let a = await fetchLater("a", 10)
    let b = await fetchLater("b", 10)
    print("{a}, {b}")
}
```

```output
a ready, b ready
```
