# Work off the main thread

Written against commit 72d7fee. Status: approved on 2026-12-28 with one change, `@unchecked` for Qt's own threads. Facts about today's code are cited by file and line. One was run: the program under "The problem", piped to `cutec check /dev/stdin`.

## The problem

A log viewer for files of several gigabytes, image thumbnails and a folder search need work off the main thread. Today the only way is a Qt thread, and the compiler knows nothing about threads. This passes `cutec check`:

```cute
import Qt.Widgets
object Worker: QThread {
    weak var label: QLabel?
    signal found(n: Int)
    var n: Int = 0
    init(label: QLabel) { self.label = label }
    override fn run() {
        label!.text = "from a thread"     // a widget, off the main thread
        n += 1                            // the main thread reads `n`
        found(n)                          // receivers run on either thread
    }
}
fn main() {
    let l = QLabel()
    let w = Worker(l)
    w.start()
    w.wait()
    let t = QThread()
    w.moveToThread(t)
}
```

The runtime does not make this safe. `Registry` and `Takeovers` take a lock (`runtime.h:189`, `runtime.h:326`). `Watch` holds a `QPointer` (`runtime.h:521`), so `Checked` and `Weak` (`runtime.h:945`, `runtime.h:986`) cannot follow an object deleted on another thread. `Selves` (`runtime.h:231`) and `Owned` have no lock at all.

## The design in one paragraph

`background f(a, b)` runs a free function on a pool thread. The arguments are copied in and the result is copied out, and only values may cross. The compiler works out, over calls, whether `f` touches anything that belongs to another thread. Qt is refused unless the binding says a member is safe. A job has no reference to any object of the main thread, so it cannot touch a dead one. Starting threads in any other way needs the mark `@unchecked`.

## What changed from the first proposal

The first proposal was `await background(|| parse(data))`. It is replaced by `await background parse(data)`.

- A closure captures names without saying so: `self`, a `var`, a widget. Each needs its own rule and message. With a call, the argument list is the whole border.
- A function type says nothing about what a value does (`types.rs`, `FnSig`), so `background(f)` with a stored `f` cannot be checked.
- A call has nowhere to hide a capture, so no capture analysis is needed.

The rest holds: values only, and a job may create objects that die with it. Two points need more than the proposal said. "Qt values" cannot all cross, and cancelling cannot rely on the rule that stops an `async fn` whose object is gone.

## Syntax

```cute
let n = await background count(path)          // one result

let job = background thumbnail(path, 128)     // a handle: Job<QImage>
job.cancel()
let image = await job                         // QImage?, null when cancelled

fn search(path: String, needle: String, out: Sink<Match>) { ... }
let found = background search(path, "error")  // Stream<Match, Unit>
while let batch = await found.next() {        // batch: [Match]
    show(batch)
}
```

- `background` is a word only when a call follows it directly, so existing names keep working.
- It takes a call of a free function or of a struct method. A method of an `object` or `class` is refused, because `self` would cross.
- Arguments are evaluated on the calling thread, left to right, and then copied.
- `await background f(x)` needs `async fn`, as every `await` does.
- A handle that is neither stored nor used is an error: dropping it cancels the job.
- `cancelled()` is a built-in that returns `Bool`. Outside a job it is `false`.
- `Job`, `Stream` and `Sink` are built-in type names. A declaration of the program with one of these names wins, as for imported names. Tests in `tests/run` already declare `Job` and `Sink`.

## What may cross

| May cross | May not cross |
|-----------|---------------|
| `Int`, sized integers, `Float`, `Float32`, `Bool`, `String` | any object, `owned`, `weak`, `child` |
| enums whose payloads may cross, Qt enums and flags | an instance of a `class`, also inside a struct or list |
| a struct whose fields all may cross, private ones too | an interface value |
| `T?`, lists, sets, maps and `Result` of what may cross | a function value or local closure |
| Qt value types that the bindings mark `@sendable` | `Job`, `Stream`, `Sink` (see below) |

A nullable field is `std::optional` and needs no rule.

Qt's implicit sharing is safe where copying and detaching are all that happens, because the reference count is atomic. It is not safe where a `const` method writes a cache into the shared data. So the list is explicit. The first set is: `QByteArray`, `QChar`, `QDate`, `QTime`, `QDateTime`, `QUrl`, `QUuid`, `QPoint`, `QPointF`, `QSize`, `QSizeF`, `QRect`, `QRectF`, `QColor`, `QRegularExpression`, `QImage` and the `QJson` types.

Left off on purpose:

- `QPixmap`, `QBitmap`, `QIcon`, `QCursor` belong to the GUI thread. Send a `QImage` and call `QPixmap.fromImage` afterwards.
- `QFileInfo` and `QDir` fill caches in shared data. Send the path.
- `QVariant` can hold an object pointer, and `QModelIndex` holds one.
- `QFont` and `QPainterPath` have caches. A job may make its own.

`Sink` may be passed on to another function inside the same job. It cannot be stored, returned or captured by a stored closure.

## How a function is known to be safe

It is inferred, like `deletes.rs` and struct `const`. Unlike `deletes.rs`, which joins bodies by bare name, this uses the resolved target that `lower.rs` already has. Bare names would let one unsafe `parse` poison every `parse`.

A body is **not** safe for the background when it:

1. calls, reads or sets a Qt or `@cpp` member that is not marked `@background`;
2. uses `await`, `background` or `removeLater`;
3. calls a function value, except a closure written in that job or a parameter covered by rule 6;
4. reads a constant whose type may not cross or whose initialiser is not safe;
5. calls, constructs or dispatches to something that is not safe.

Rules that follow from dispatch and construction:

6. A function that only calls a function parameter (the unmarked, not `@stored` kind) is safe when what the call site gives it is safe. So `rows.filter(f)` and helpers of your own work with closures written inside the job.
7. A call of a `@virtual` method or an overridden method is safe when every version is. A call through an interface is safe when every implementation is.
8. Constructing an object or class in a job requires its field defaults, `init`, `deinit`, handlers and overrides of Qt methods to be safe.
9. A generic function or class member records what it needs of `T`, as `generics.rs` does now: "`T` may cross" and "this method of `T` is safe". Each use is checked with the concrete type.

Objects made in the job may use signals, `on` and `connect` among themselves. Delivery is direct. Nothing that needs an event loop is marked safe: `QTimer`, the network classes, `deleteLater`, `@owned(deleteLater)` results.

There are no globals in Cute, and every static Qt function such as `QApplication.instance` or `QThread.currentThread` is unmarked. So the argument list is the only way an outside object could enter a job, and it refuses objects.

### `print`, constants, run-time state

- `print` is allowed. `cute::print` writes the text and the newline in two calls (`runtime.h:93`), so it must build one buffer and write once.
- A constant is made on first use as a C++ function-local static, which is safe to race. A job may read it when its type may cross and its initialiser is safe. A `QPixmap` constant is refused.
- Qt functions that are not reentrant are simply not marked.

### Modules

The importer reads the sources of what it uses (`modules.md`), so it computes the same facts. A body edit in a library can then refuse an importer, as effects already can. The message prints the chain of calls.

`@background` may be written on a function or method. It asks the compiler to check the body where it is declared, so a library finds its own mistakes. It is **required** in a named module on a `@virtual` method or interface method that a job is to call, because unknown importers may override it. Every override and implementation must then be safe.

A `@cpp` declaration of user C++ is safe only when it says `@background`. That is a promise the compiler cannot check.

### What the bindings say

An allow list. Everything unmarked is refused, so a new Qt version or a new class adds no holes.

```
QByteArray @sendable @background
QFile @background
QDir @background
QDir.setCurrent @main
QImageReader.supportedImageFormats @background
```

- `Type @background` covers constructors and non-static methods declared on that type. It is a hand-written rule in `bindings/qt6/overrides`.
- A static function needs its own mark, because statics are where process-wide state lives.
- A method whose result is an object of an unmarked class is not covered.
- `@main` removes one member from a marked type.
- A marked base does not mark its derived classes.

First set: the `@sendable` types, `String` and the containers, `QFile`, `QSaveFile`, `QFileDevice`, `QIODevice`, the few `QObject` members a job needs, `QDirIterator`, `QDir`, `QFileInfo`, `QTextStream`, `QImageReader`, `QImageWriter`, `QPainter`, `QElapsedTimer`, `QCryptographicHash`, `QLocale`, and `QThread.msleep`.

### SQL connections

A job opens, uses and removes its own connection: `QSqlDatabase`, `QSqlQuery`, `QSqlError` and `QSqlRecord` are `@background` and not `@sendable`, so no handle crosses. The names of connections are process-wide all the same. Adding a name that is in use removes the connection that has it, and removing deletes the driver at once, under a query that another thread may be running on it. Types cannot see a name, so this is checked at run time. `addDatabase`, `removeDatabase` and `cloneDatabase` go through `cute/sql.h` on every thread (`@call` in `overrides/QtSql.txt`). Under one lock it records which job added a name and ends the program, naming the connection, when:

- a job adds or removes a name that another thread added,
- the main thread adds, removes or clones a name that a job added.

A name that no connection has is anyone's to add. A job removes what it adds: a name it leaves behind stays its own after it has ended. In a job, `addDatabase` without a connection name is a compile error (`@named_in_job`), because it stands for the default connection.

Not covered: connections that C++ or QML adds or removes without these calls. A job cannot take such a name, but C++ can remove a job's connection under it.

## Progress and streams

A function whose last parameter is `Sink<P>` is a stream. The launch leaves that argument out.

```cute
fn walk(dir: String, out: Sink<String>) {
    let it = QDirIterator(dir, QDir.Files, QDirIterator.Subdirectories)
    while it.hasNext() {
        if !out.send(it.next()) { return }
    }
}
```

- `out.send(x)` returns `false` when the job is cancelled.
- The queue holds 1024 items. `send` blocks when it is full. `out.setLimit(n)` changes the number.
- The limit counts items, not bytes. A job that sends long strings should cut them.
- `await s.next()` gives everything queued as one `[P]`, or `null` when the job has ended and the queue is empty, or when it was cancelled.
- `next` always goes through the event loop, also when items are waiting. Without this a fast producer would keep the loop from drawing.
- `await s` gives the function's result and throws away pieces not yet read, so it cannot deadlock against a full queue.
- Two coroutines waiting in `next` on one stream stop the program with a message.
- A job blocked in `send` gives its pool slot back (`releaseThread`, then `reserveThread`), so a slow reader cannot starve other jobs.

## Cancelling

A job is cancelled by any of these:

| Cause | How it is noticed |
|-------|-------------------|
| `job.cancel()` | at once |
| the last handle is dropped | handle destructor |
| an object that the awaiting `async fn` works on is deleted | the await connects to `destroyed` of each object in the function's `Guard` |
| the application ends | `qAddPostRoutine` |

The third row is needed. `Guard` is only asked after a resume (`async.h:33`), and a coroutine that is stopped is never resumed again (`async.h:49`). Reading `qcoro/impl/taskfinalsuspend.h`, such a frame is also never freed, so its handles are never dropped. This is inference, not measured.

For the same reason a cancelled job does not stop its awaiter for good. A search box cancels on every key, and each would leave a frame behind. Instead:

- `await job` gives `R?` and `next` gives `null`, at once, without waiting for the thread to finish.
- `cancel` empties the queue, so no stale result arrives.
- `await background f(x)` without a handle gives `R`. It can only be cancelled by deleting the object or ending the program, and then the function stops as it does today.

An `async fn` of a `class` keeps its instance alive, so dropping the last outside reference does not cancel. Call `cancel`.

Cancelling is cooperative. The job sees it through `cancelled()` or `send`. A thread cannot be stopped safely from outside, and Cute has no exceptions to unwind with.

At the end of the program every job is cancelled and waited for, up to 2 seconds, before the application object is destroyed. If one is still running, the runtime prints `cute: a background job did not stop; ending the program`, flushes output and calls `std::_Exit` with the program's exit code. Jobs share no memory with the rest, so the risk is a half-written file, which `QSaveFile` avoids. Test runs cancel and wait after each test.

## Failures

| Case | What happens |
|------|--------------|
| a run-time check fails in a job | `cute::fail` prints its message and aborts the whole program, as on the main thread |
| `Result` | crosses like any value; `T` and `E` must both be allowed to cross |
| all pool threads busy | the job waits in first-in order; a job cancelled while waiting never starts |
| a job started from a job | refused at compile time |
| deep recursion | pool threads get an 8 MB stack |
| out of memory | ends the program, as on the main thread |

The pool is private to Cute, with `max(2, QThread.idealThreadCount())` threads, so that long jobs do not starve Qt's own users of the global pool.

## Generated C++

```cpp
// let job = background search(path, needle)
auto job = cute::stream<Match, void>(
    [a = path, b = needle](cute::Sink<Match> out) { cute_fn::search(a, b, out); });

// while let batch = await job.next()
auto cute_t1 = co_await job.next(cute_guard);
co_await cute_guard.alive();
```

The lambda holds copies. It never holds a `Checked`, a `Weak` or `this`.

**Runtime.** A new `runtime/cute/background.h`:

- a job state holding the flag, queue, result, mutex and condition variable;
- `Job<R>`, `Stream<P, R>` (handles that share that state) and `Sink<P>`;
- submission through a `std::mutex`-guarded list of jobs and `QThreadPool::start` of one runnable that is reused, so no new CMake component is needed;
- completion through a mutex-guarded ready list, followed by an event without content, posted to an object on the main thread that is never destroyed.

A coroutine always resumes on the main thread. No Cute frame moves between threads.

The registry needs no change. A job's objects are confined to its thread, its entries are added under the lock, and `Life::gone` (`runtime.h:319`) is read only by the thread that holds the object. This has to be confirmed by the sanitizer test in step 2, in particular `take_cleared` and `unbind_all`, which walk every entry.

**Long loops.** Pool threads are scheduled by the operating system, so a job does not need to yield. It only needs to look at `cancelled()`. A long loop on the main thread is moved to a job, or does `await sleep(0)` as `apps/feeds/src/refresher.cute:107` does.

## Today's threads

A program may still use them, and has to say that nothing checks it (decided by the user):

```cute
@unchecked object Worker: QThread {
    override fn run() { ... }
}

@unchecked fn startOn(thread: QThread, worker: Worker) { worker.moveToThread(thread) }
```

`@unchecked` goes on an `object`, a method or a free function. Only marked code may derive
from `QThread`, construct one, or call `moveToThread`, `QThreadPool.start`, `tryStart`,
`startOnReservedThread` and `QQuickWindow.scheduleRenderJob` (added in step 1: it runs a
`QRunnable` on the render thread). Taking one of these as a function value counts as a call.
A Qt method cannot meet a requirement of an interface, so no call through an interface
reaches them. A marked object covers all its methods. The mark does not spread:
code that calls a marked function or makes a marked object needs none, and `start` of a
marked object is an ordinary call. Nothing else is switched off by it: ownership, types and
the run-time checks stay as they are. In a job, unchecked code is not safe and is refused.
The static functions of `QThread` need no mark. No program in `apps`, `examples` or `tests`
uses any of these today.

## Tests

- `tests/fail` for each row of "Error messages", `tests/check` for accepted programs, `tests/modules` for a library function that is safe, one that is not, and a required `@background`.
- `tests/emit` golden for one job and one stream.
- `tests/run`: result, stream with a full queue, cancel before start, during `send` and during a wait, object deleted while waiting, quit with a job running, quit with a job that ignores cancel, a failed check in a job (`abort_` directory).
- A variant of the run tests built with `-fsanitize=thread`.

Qt is not instrumented, so the sanitizer does not see `QMutex` or Qt's event queue. Every handoff of Cute data therefore goes through `std::mutex`, which it does see, including the list of jobs to start and the list of jobs that are ready. Step 2 showed that giving
`QThreadPool::start` a function, or `invokeMethod` one, is already a reported race: each makes an
object in instrumented code on one thread and reads it on another through Qt's lock. Hence the
reused runnable and the empty event. The same blindness works the other way too: an access that
happens inside a Qt library, such as `QByteArray::count`, is not seen at all, so a clean run says
nothing about races inside Qt. Run with `TSAN_OPTIONS=ignore_noninstrumented_modules=1:halt_on_error=1`. A suppression is added only for one named function with a written reason, never for a whole Qt library.

Two canary programs with deliberate races, one on a plain variable and one on the buffer of a shared container, must be reported. If they are not, the other results mean nothing and the suite fails.

## Error messages

| Situation | Message |
|-----------|---------|
| object argument | ``` `w` cannot go to the background: a `QLabel` belongs to the thread that made it; pass the values you need ``` |
| class inside a value | ``` `Request` cannot go to the background: its field `cache` is a `Cache`, a class, which would be shared by two threads ``` |
| GUI value | ``` a `QPixmap` cannot leave the background: it belongs to the main thread; return a `QImage` ``` |
| function value | ``` a function value cannot go to the background: nothing says what it touches ``` |
| method launch | ``` `background` cannot call a method of an object: `self` would be used by two threads; make `load` a function and pass it the values ``` |
| unsafe call | ``` `summarize` cannot run in the background: it calls `report`, which calls `QLabel.setText`, which is not marked safe there ``` |
| job from a job | ``` `scan` cannot run in the background: it starts a job of its own ``` |
| constant | ``` `render` cannot run in the background: it reads `logo`, a `QPixmap` ``` |
| unused handle | ``` this job is cancelled at once: keep the handle or `await` it ``` |
| Qt thread | ``` nothing checks what a Qt thread touches: use `background`, or mark `Worker` with `@unchecked` ``` |
| missing mark | ``` a job can call `describe` of module `Models` only when it is marked `@background` ``` |

## Decisions

| Question | Recommendation and reason |
|----------|---------------------------|
| Closure or call | A call. The argument list is then the whole border, and no capture rule is needed. |
| Inferred or written | Inferred, with `@background` as a checked promise. Writing it on every helper would be noise, but a library needs a way to fix its contract. |
| Allow or deny list for Qt | Allow. A missing mark costs one override line, while a missing ban is a crash that appears rarely. |
| Methods of objects | Refused. Sharing `self` is the race this design exists to stop. |
| `Sink` parameter or `yield` | A parameter. It needs no new statement and helpers can send too. |
| New loop form or `next` | `while let batch = await s.next()`. It uses syntax that exists and delivers batches. |
| Queue limit unit | Items. Bytes would need a size for every type and would still be an estimate. |
| What a cancelled await does | Gives `null`. Stopping for good would leave a coroutine frame behind on each cancel. |
| Exceptions for cancel | None. Unwinding through Qt frames is undefined, and Cute has no exceptions. |
| Jobs that ignore cancel | End the process after 2 seconds. Waiting can hang forever, and jobs share nothing that exit could corrupt. |
| Thread pool or QtConcurrent | `QThreadPool`. It is in Qt Core and the futures would add nothing to the awaiter. |
| Coroutine moving to a pool | No. Guards and checked references in the frame would be touched off the main thread. |
| Jobs from jobs | Refused for now. A parent waiting on a child in a full pool deadlocks. |
| Old Qt threads | Refused without `@unchecked` (the user's choice). The mark can be searched for in a review, and programs that need a Qt thread stay possible in Cute. |
| Sanitizer noise | Synchronise with `std` types and ignore uninstrumented modules. Wide suppressions would hide our own races. |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| `await background(\|\| ...)` | Hidden captures; see above. |
| Let objects move to a thread and track the thread of each | Needs thread kinds on every reference type and every signal. |
| Refuse only widgets | Deny list: globals, models, class instances and timers stay open. |
| Run-time thread check in every `Checked` | Finds races only when they happen and costs every access. |
| Worker processes | Values would have to be serialised, which is too slow for gigabytes and images. |
| A written effect on function types (`background fn(Int)`) | A second function type that spreads through every signature. Revisit if jobs need stored callbacks. |

## Left out

- Jobs from jobs, `parallel map`, priorities, several pools.
- Shared mutable state: atomics, locks, shared read-only objects. Two jobs cannot share a large index without copying the handle to its lists.
- Function values as arguments of a job.
- Interrupting a blocking Qt call.
- Network and SQL in jobs.
- Limits by bytes on streams.
- Windows shared modules, refused already.

## Compiler changes by file

| File | Change | Lines |
|------|--------|-------|
| `parser.rs`, `ast.rs`, `fmt.rs` | `background call` | 80 |
| `types.rs` | `Job`, `Stream`, `Sink` | 60 |
| new `background.rs` | what may cross, records per body, fixed point, chain messages | 600 |
| `lower.rs`, `lower/closures.rs` | record reasons and targets, launch, awaits, guard hook | 450 |
| `generics.rs` | the two new needs | 100 |
| `symbols.rs`, `modules.rs` | marks, thread refusals, exported facts | 180 |
| `cute-bindgen` | `@sendable`, `@background`, `@main` | 100 |
| `bindings/qt6/overrides` | the lists | 150 |
| `runtime/cute/background.h`, `runtime.h`, `async.h` | jobs, `print`, shutdown | 400 |
| tests, scripts, CMake, docs | | 1000 |

About 3100 lines. The counts are estimates.

## Risks

1. A wrong mark in the bindings is a silent race. Each mark needs a look at Qt's documentation and source, and the set should grow slowly.
2. A way into a job that skips the analysis is also silent: a conversion, a generated `==`, a destructor, string formatting of an object. Every place that emits a call must record it. Start by refusing what is not recorded.
3. Cooperative cancel depends on the author. A loop without `cancelled()` keeps a pool thread busy.
4. Programs outside this repository that use Qt threads need the mark from now on.
5. Body edits in a library can refuse importers.
6. Not tried: the sanitizer with this Qt build, `QImageReader` plugins and fonts on pool threads, `qAddPostRoutine` with `run_async`, the cost of `destroyed` connections per await.

## Implementation steps

| # | Step | Depends on | Acceptance test |
|---|------|------------|-----------------|
| 1 | `@unchecked` for Qt threads; `print` writes once (200 lines) | none | Program 8 is refused without the mark and runs with it. Everything else is unchanged. |
| 2 | `background.h` and the sanitizer harness, driven by hand-written C++ (500) | none | Result, stream, cancel and exit tests pass clean; both canaries are reported. |
| 3 | `await background f(x)` for free functions; values that are not Qt; interfaces, virtuals, generics and constants refused (800) | 2 | Programs 1, 2, 3, 6, 7, 9. |
| 4 | Binding marks and first Qt set (350) | 3 | Programs 4 and 10; a thumbnail job returns a `QImage` under the sanitizer. |
| 5 | Handles, `cancel`, `cancelled`, guard hook, shutdown (350) | 3 | Delete the waiting object: the job sees `cancelled()`. Quit: the program ends within 2 seconds. |
| 6 | Streams (350) | 5 | 1,000,000 items with a limit of 16 keep at most 16 queued; the log viewer core runs. |
| 7 | Dispatch, generics, constants, modules, `@background` (600) | 3 | `tests/modules` cases; program 5 and a generic `largest` in a job. |

Until step 7, everything not yet analysed is refused, so each step is sound alone.

## What step 3 does, and where it differs

- A struct method can be started only if it does not change the struct, since
  the job would change a copy.
- The analysis is not a list of unsafe things: a name, member or call that
  lowering did not mark is unsafe, and so is any value of a type that may not
  cross.

## What step 4 does, and where it differs

- A function value that a job made may be stored and called. Every one of them
  comes from code that is analysed, so rule 3 does not need to refuse them.
- `QDirIterator` is not marked: Qt's documentation says nothing about its
  reentrancy. The walk in "Progress and streams" needs it.
- `QObject`'s own members are not marked. A job's Cute objects use their own.
- A method marked `@owned(deleteLater)` is refused whatever its marks are.
- Which `QThread` members are safe is one: the static `msleep`.

## What step 5 does, and where it differs

- A handle counts as used when it is read, stored or passed on. A variable that
  is written and never read is reported; one that is only assigned to later is
  not.
- The exit code is recorded as `main` returns, or as the event loop of an
  `async fn main` ends, not by the job runtime.
- After each test the runtime also delivers what it queued for the main thread,
  so that a coroutine of one test does not resume in the next.

## What step 6 does, and where it differs

- A stream is not awaited at once: `await background f(x)` of a function with a
  `Sink` is refused, since nothing could read the pieces.

## What step 7 does, and where it differs

- An importer does not analyse the bodies of a used module. It may run only what
  is marked `@background` there, which the library's own build checks. This
  replaces "the importer reads the sources of what it uses": a body edit in a
  library cannot refuse an importer, and the library's author says what is
  meant to run in a job.
- So in a job of an importer, the classes and objects of a used module cannot be
  created, nor its constants read. Its functions can return them, and a struct
  without default values can be made.
- Generic bodies record nothing per type parameter. A value of `T` can only have
  come from the caller, which was checked, and a constraint's method is a call of
  every implementation, not only of the type that was given.

## Ten programs

**1. Accepted.**

```cute
fn words(text: String) -> Int { text.split(" ").size() }
async fn main() {
    print("{await background words("a b c")}")
}
```

**2. Refused:** ``` `label` cannot go to the background: a `QLabel` belongs to the thread that made it; pass the values you need ```

```cute
import Qt.Widgets
fn read(label: QLabel) -> String { label.text }
async fn show(label: QLabel) {
    print(await background read(label))
}
fn main() {}
```

**3. Refused:** ``` `summarize` cannot run in the background: it calls `warn`, which calls `QMessageBox.information`, which is not marked safe there ```

```cute
import Qt.Widgets
fn warn(text: String) { QMessageBox.information(null, "log", text) }
fn summarize(text: String) -> Int {
    if text.isEmpty() { warn("empty") }
    text.size()
}
async fn main() { print("{await background summarize("")}") }
```

**4. Accepted.** The job makes a file and a class instance, and both die there.

```cute
class Tally {
    var lines: Int = 0
    fn add() { lines += 1 }
}
fn count(path: String) -> Int {
    let file = QFile(path)
    if !file.open(QIODevice.ReadOnly) { return -1 }
    let tally = Tally()
    while !file.atEnd() {
        file.readLine()
        tally.add()
    }
    tally.lines
}
async fn main() { print("{await background count("app.log")}") }
```

**5. Refused:** ``` `Request` cannot go to the background: its field `cache` is a `Cache`, a class, which would be shared by two threads ```

```cute
class Cache { var hits: Int = 0 }
struct Request { path: String, cache: Cache }
fn load(r: Request) -> Int { r.path.size() }
async fn main() {
    print("{await background load(Request("a", Cache()))}")
}
```

**6. Refused:** ``` `background` cannot call a method of an object: `self` would be used by two threads; make `load` a function and pass it the values ```

```cute
object Model: QObject {
    var rows: [String] = []
    fn load() { rows.append("x") }
    async fn refresh() { await background load() }
}
fn main() {}
```

**7. Refused:** ``` a function value cannot go to the background: nothing says what it touches ```

```cute
fn apply(n: Int, f: fn(Int) -> Int) -> Int { f(n) }
async fn run(@stored f: fn(Int) -> Int) {
    print("{await background apply(1, f)}")
}
fn main() {}
```

**8. Refused:** ``` nothing checks what a Qt thread touches: use `background`, or mark `Worker` with `@unchecked` ```
With `@unchecked` before `object` it is accepted.

```cute
object Worker: QThread {
    var n: Int = 0
    override fn run() { n += 1 }
}
fn main() { Worker().start() }
```

**9. Refused:** ``` `outer` cannot run in the background: it starts a job of its own ```

```cute
fn inner() -> Int { 1 }
fn outer() -> Int {
    let job = background inner()
    job.cancel()
    0
}
async fn main() { print("{await background outer()}") }
```

**10. Refused:** ``` a `QPixmap` cannot leave the background: it belongs to the main thread; return a `QImage` ```

```cute
import Qt.Gui
fn thumbnail(path: String) -> QPixmap { QPixmap(path) }
async fn main() {
    let p = await background thumbnail("a.png")
    print("{p.width()}")
}
```

## The log viewer's core

The index keeps the offset of every 1024th line. Keeping every offset of a 5 GB file would take hundreds of megabytes.

```cute
import Qt.Widgets

struct Index { marks: [Int], lines: Int }
struct Match { line: Int, text: String }
enum LogError { Open(String), Read(String) }

fn indexLines(path: String, progress: Sink<Int>) -> Result<Index, LogError> {
    let file = QFile(path)
    if !file.open(QIODevice.ReadOnly) { return Err(LogError.Open(file.errorString())) }
    let newline = "\n".toUtf8()
    let size = file.size()
    var marks: [Int] = [0]          // where lines 0, 1024, 2048, ... start
    var lines = 0
    var offset = 0
    var partial = false
    while !cancelled() {
        let block = file.read(1048576)
        if block.isEmpty() { break }
        var at = block.indexOf(newline)
        while at >= 0 {
            lines += 1
            if lines % 1024 == 0 { marks.append(offset + at + 1) }
            at = block.indexOf(newline, at + 1)
        }
        offset += block.size()
        partial = !block.endsWith(newline)
        progress.send(offset * 100 / max(size, 1))
    }
    if !cancelled() && offset < size { return Err(LogError.Read(file.errorString())) }
    if partial { lines += 1 }
    Ok(Index(marks, lines))
}

fn searchFile(path: String, needle: String, out: Sink<Match>) -> Result<Unit, LogError> {
    let file = QFile(path)
    if !file.open(QIODevice.ReadOnly) { return Err(LogError.Open(file.errorString())) }
    var number = 0
    while !file.atEnd() && !cancelled() {
        let text = String.fromUtf8(file.readLine())
        number += 1
        if text.contains(needle) {
            if !out.send(Match(number, text.left(500))) { break }
        }
    }
    Ok()
}

object LogView: QWidget {
    var path: String = ""
    var index: Index? = null
    var indexing: Stream<Int, Result<Index, LogError>>? = null
    var searching: Stream<Match, Result<Unit, LogError>>? = null
    child var bar: QProgressBar
    child var results: QListWidget
    child var status: QLabel

    init() {
        bar = QProgressBar(parent: self)
        results = QListWidget(parent: self)
        status = QLabel(parent: self)
    }

    async fn open(file: String) {
        close()
        path = file
        let job = background indexLines(file)
        indexing = job
        while let batch = await job.next() {
            for percent in batch { bar.value = percent }
        }
        if let done = await job {              // null when cancelled
            match done {
                Ok(found) => {
                    index = found
                    status.text = "{found.lines} lines"
                }
                Err(e) => status.text = describe(e)
            }
        }
    }

    async fn search(needle: String) {
        searching?.cancel()
        results.clear()
        if needle.isEmpty() { return }
        let job = background searchFile(path, needle)
        searching = job
        var shown = 0
        while let batch = await job.next() {
            for m in batch {
                results.addItem("{m.line}: {m.text}")
            }
            shown += batch.size()
            if shown >= 10000 {
                status.text = "first {shown} matches"
                job.cancel()
            }
        }
        if let done = await job {
            match done {
                Ok() => status.text = "{shown} matches"
                Err(e) => status.text = describe(e)
            }
        }
    }

    fn close() {
        indexing?.cancel()
        searching?.cancel()
        index = null
        results.clear()
    }

    fn describe(e: LogError) -> String {
        match e {
            LogError.Open(why) => "cannot open: {why}"
            LogError.Read(why) => "cannot read: {why}"
        }
    }
}
```

Typing a new search cancels the old job. The old `search` gets `null` from `next` and from `await job`, and returns. Deleting the window cancels both jobs through the guard. A file without newlines makes `readLine` read all of it into memory; reading lines in bounded pieces is left to the application.

## Additions from the review

- A cancel after the job has finished but before its result was read also gives `null`. The
  log viewer's `open` depends on it: a finished index of the old file must not arrive after
  `close`.
- Closing the window while a job writes a file is the application's business: it awaits the job
  before it lets the window close, as `apps/tracker` does with a save. The two seconds at the
  end of the program are for jobs that nobody waits for.
- The claim that a coroutine whose object was deleted is never freed concerns programs of today.
  It has to be measured with the leak checker in step 2, and fixed there if it is true.
