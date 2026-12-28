# A test framework for Cute programs

Written against commit 33fc96e. The C++, the support header and the CTest
discovery shown here were hand-written and run in `exp-testing/` next to this
file.

## The problem

Someone writing a Cute app has no way to test it except `print` and comparing
stdout. They need assertions that show the values, async tests, widget input,
and a way to check that a program stops where it should.

## Chosen design

Tests live in `.cute` files listed in `cute_add_test`. Each file becomes one Qt
Test executable, each `test` one test function and one CTest entry.

```cmake
enable_testing()
cute_add_test(todo TARGET app FILES test/todo_test.cute)
```

```sh
cmake --build build --target check           # build and run everything
ctest --test-dir build -R todo               # filter by name
build/todo.todo_test adds_an_item            # one test, directly
```

```cute
// test/todo_test.cute
import Qt.Widgets

setup   { QDir.current().mkpath("data") }       // before each test in this file
cleanup { QDir("data").removeRecursively() }    // after each test, pass or fail

test "adds an item" {
    let w = TodoWindow()
    Test.type(w.input, "milk")
    Test.click(w.addButton)
    assert w.list.count == 1
    assert w.status.text == "1 left", "status follows the list"
}

test "add emits once" {
    let w = TodoWindow()
    let changed = Test.spy(w.remainingChanged)
    w.input.text = "milk"
    Test.key(w.input, Qt.Key_Return)
    assert changed.count == 1
}

@timeout(2000) async test "fetch reports a missing file" {
    let r = await fetch(QUrl.fromLocalFile("/nonexistent"))
    assert r.isErr()
}

test "a bad row stops the program" {
    let rows = [1]
    assert stops("outside a list") { print("{rows[5]}") }
}

test fn filled(n: Int) -> owned TodoWindow {     // helper that may assert
    let w = TodoWindow()
    for i in 0..n {
        w.input.text = "x{i}"
        w.add()
    }
    assert w.list.count == n
    w
}
```

### Forms

| Form | Meaning |
|------|---------|
| `test "name" { }` | a test |
| `async test "name" { }` | a test that can `await` |
| `@timeout(ms)` | limit for an async test, default 5000 |
| `setup { }`, `cleanup { }` | at most one each per file, not async |
| `test fn name(...)`, `test async fn` | helper that may `assert`, callable from test code only |
| `assert cond` or `assert cond, "note"` | fail the test when false |
| `assert stops("text") { }` | the block must end the program with `text` on stderr |

`test`, `setup`, `cleanup` and `assert` are keywords only in the places shown.
A user function called `assert` or `test` type-checks today and keeps working
outside test files.

### Test namespace

Available in test files without an import:

| Call | Qt |
|------|----|
| `Test.click(w)`, `Test.click(w, at: QPoint)`, `Test.doubleClick(w)` | `QTest::mouseClick`, `mouseDClick` |
| `Test.type(w, "text")` | `QTest::keyClicks` |
| `Test.key(w, Qt.Key_Return, modifiers)` | `QTest::keyClick` |
| `Test.spy(obj.signal) -> SignalSpy` | `QSignalSpy` |
| `spy.count`, `spy.wait(ms) -> Bool`, `spy.arg(i, n) -> QVariant`, `spy.clear()` | same |
| `Test.tempDir() -> String` | `QTemporaryDir`, removed after the test |

A click on a widget that was never shown works (measured).

### Waiting for signals

`await obj.signal` already exists and is bounded by the test timeout. It misses
a signal emitted before the `await`, which every synchronous emit is. For those,
create a spy first, act, then read `count` or call `wait`. `QSignalSpy` handles
a struct argument in a namespace with no registration (measured:
`spy count=1 n=7`).

### Failure output

Measured from the prototype:

```
FAIL!  : CuteTests::adds_numbers() assert xs == [1, 3]: second element
   left:  [1, 2]
   right: [1, 3]
   Loc: [app_test.cute(6)]
FAIL!  : CuteTests::reply_arrives() assert v == 42
   left:  41
   right: 42
   Loc: [app_test.cute(22)]
FAIL!  : CuteTests::index_outside_the_list_stops() expected the program to stop with "outside a list", but it kept running
FAIL!  : CuteTests::never_answers() timed out after 300 ms; the rest of this run is skipped
```

For `==`, `!=`, `<`, `<=`, `>`, `>=` at the top of the condition, both sides are
evaluated once, left to right, and printed. Other conditions print their source
text only. Values print as: numbers and `Bool` as Cute interpolates them,
strings quoted and escaped, lists, sets and maps element by element, structs as
`Name(field: value)`, enums as `Case(...)`, null as `null`, objects as
`Type "objectName"`, anything else as `<Type>`.

`==` is Cute's `==`, so floats compare exactly, as in the program under test.

## Generated C++

```cpp
#include "cute/test.h"

class CuteTests : public QObject {
    Q_OBJECT
private Q_SLOTS:
    void init()    { cute::test::run([] { /* setup */ }); }
    void cleanup() { cute::test::run([] { /* cleanup */ }); }
    void adds_numbers() { cute::test::run([] {
        const QList<qint64> xs{1, 2};
        const QList<qint64> cute_r{1, 3};
#line 6 "/abs/app_test.cute"
        if (!(xs == cute_r)) cute::test::fail(u"assert xs == [1, 3]: second element\n   left:  %1\n   right: %2"_s
            .arg(cute::test::repr(xs), cute::test::repr(cute_r)), __FILE__, __LINE__);
    }); }
    void reply_arrives() { cute::test::run_async(+[]() -> QCoro::Task<void> {
        ...
        co_await check(41);
    }, 2000, __FILE__, __LINE__); }
};
QTEST_MAIN(CuteTests)
#include "todo_test.moc"
```

`QTEST_MAIN` creates a `QApplication` when Widgets is linked. The core of
`runtime/cute/test.h`, about 90 lines in the prototype:

- **`fail`** calls `QTest::qFail(message, file, line)` and throws
  `cute::test::Abort`. `run` catches it at the end of the test.
- **`run_async`** starts the coroutine and runs a local event loop until it ends
  or the timer fires. An `Abort` thrown in an awaited function passes through
  QCoro to the test (measured). On timeout it reports, prints and calls
  `std::_Exit(1)`: the suspended coroutine could otherwise resume inside a later
  test. CTest runs each test in its own process, so nothing is lost there.
- **`stops`** starts the same executable again with the same test name and an
  environment variable naming the block. The child runs the test up to that
  block, runs it, and exits 0 if it survives. The parent requires a crash exit
  and the text on stderr. The child sets `RLIMIT_CORE` to 0 and gets
  `-nocrashhandler`; without that flag Qt Test ran gdb for a stack trace and
  printed 328 lines for an expected abort (measured). It works inside an async
  test after an `await` (measured).

## Why Qt Test underneath, and where it is not used

Used: the runner, per-test output, `init`/`cleanup`, `-functions`, `qFail`,
`QSignalSpy`, `QTest` input, and XML or JUnit reports through `-o`.

Not used:

- `QVERIFY` and `QCOMPARE`. They expand to `return`, which is wrong in a helper
  (the test carries on) and does not compile in a coroutine. `QCOMPARE` also
  compares floats fuzzily and cannot print Cute types.
- Data-driven `_data` functions. A `for` loop with `assert` covers it; add
  table syntax later if asked.

## Exceptions, and why `assert` is restricted

Generated code has no exceptions of its own, and RAII releases `owned` values
while `Abort` unwinds. But Qt does not allow exceptions through its event loop
(measured: `Qt has caught an exception thrown from an event handler`). So
`assert` is allowed only in `test`, `setup`, `cleanup` and `test fn` bodies,
including closures called directly (`map`, `filter`). It is an error in `on`
handlers, connection closures, `tree` bindings, slots and methods.

## Testing an app, a library, and private code

A test file is compiled as part of the module it tests, so it sees `private`
top-level declarations. It does not see `private` members of a type; those stay
private to the type.

- **Library target with a module name:** the test links the library as it is and
  compiles only the test files and helpers, against the module's headers, so the
  library's C++ is the same with and without tests. Only what `modules.md` lets
  an importer override (`@virtual`, interfaces) can be overridden.
- **Executable target:** an executable cannot be linked, so the target's `.cute`
  files are compiled once more, without `fn main`, into the library
  `<target>_testlib`, which every test executable of the target links. The test
  copies the target's link libraries. With `MODULE` or `USES` the sources,
  modules, helpers and tests are listed in a manifest.

The shared library is compiled with `cutec compile --for-tests`, which makes
every method of the program virtual so that any test may override one. A test
file and its helpers are then compiled with `--tests-only`, which refuses tests
that would change the C++ of an application file, since the other test files
share it. Because a test may override a method or implement an interface,
the shared objects treat a call of any virtual or interface method of the
program as one that may delete its object. C++ sources of the target that Cute code calls must be in a library
the test can link.

For a `qt_add_qml_module` target the library is a QML module with the same URI,
files and source file properties, linked whole so that the type registration is
kept. Its `@qml` types and QML files are therefore loaded as in the program.

## QML

`Test.qml()` (`runtime/cute/test_qml.h`, `bindings/qt6/TestQml.qapi`, loaded when
a test file imports `Qt.Quick`) owns a `QQmlEngine` and the objects it created.
`setContextProperty` passes objects made in Cute, such as a fake clock, to the
QML. `load` uses `QQmlComponent::loadFromModule`; a root item is put into a
window of its size. Input goes through `QTest` and key events, so it takes the
path a user's input takes. The window is drawn with the software renderer of Qt
Quick, which needs no GPU and lets `grab` return an image.

A message that QML reports (the categories `qml` warnings, `default` messages
with a `.qml` file, and `qt.qml.*`) fails the running test with its text, at the
next call that lets the event loop run and at the end of the test. A QML test
that expects a warning has no way to say so.

`cute_add_test` takes `HELPERS` for `.cute` files that several test files share.
They may hold types and `test fn` helpers, and no tests.

## Running and filtering

`cute_add_test` creates one executable per file, so `setup` and `cleanup` are
per file without extra machinery. After each build, a script runs
`<exe> -functions` and writes one `add_test` per function, included through
`TEST_INCLUDE_FILES` (measured, five tests listed and run). Each entry sets
`QT_QPA_PLATFORM=offscreen` and `TIMEOUT 60`. `cute_add_test` also creates the
`check` target once.

CTest names are `<name>.<file stem>.<function>`. The function name is the test
name with every character outside `[A-Za-z0-9_]` turned into `_`.

## Error messages

| Situation | Message |
|-----------|---------|
| `test` outside a test file | ``` `test` belongs in a file listed in `cute_add_test` ``` |
| `assert` in a handler or method | ``` `assert` works only in `test`, `setup`, `cleanup` and `test fn`: Qt cannot unwind through a handler ``` |
| `test fn` called from app code | ``` `filled` is a test helper; only test code can call it ``` |
| `await` without `async` | today's message |
| `@timeout` on a sync test | ``` `@timeout` needs an `async test` ``` |
| two names give one function | ``tests "a b" and "a-b" would both be called `a_b` `` |
| reserved name | ``a test cannot be called `init` `` (also `cleanup`, `initTestCase`, `cleanupTestCase`) |
| two `setup` blocks | ``only one `setup` per file`` |
| `await` inside `stops` | ``` `assert stops` cannot `await` ``` |
| non-Bool condition | ``expected `Bool`, found `Int` `` |

## Rejected alternatives

| Alternative | Reason |
|-------------|--------|
| Tests inline next to the code, stripped from normal builds | Every build would have to parse and discard them, and test-only imports would leak into the app. |
| `object` with test slots, as in hand-written Qt Test | Boilerplate, and names are restricted to identifiers. |
| Own runner instead of Qt Test | Would re-implement reports, input simulation and signal spying. |
| `QVERIFY` style early return | Wrong in helpers and coroutines. |
| `fork()` for `stops` | Unsafe once Qt has threads, and Unix only. |
| Make `cute::fail` throw in test builds | Tests a different program; destructors would run that never run in production. |
| Shared fixtures as variables in a `suite` block | Needs nullable fields and `!` everywhere. Helpers returning `owned` values do the job. |

## Compiler and build changes by file

| File | Change |
|------|--------|
| `ast.rs`, `parser.rs` | `test`, `setup`, `cleanup`, `test fn` items; `assert` and `assert stops` statements |
| `fmt.rs` | format the new forms |
| `symbols.rs` | mark test-only functions; `Test` namespace from a `Test.qapi` loaded for test files |
| `lower.rs` | `assert` decomposition, placement rules, `stops` ids |
| `emit.rs` | the test class and `QTEST_MAIN`; `repr` for user structs and enums; drop `fn main` of the tested module |
| `main.rs` | `test <file>` and `helper <file>` lines in the manifest |
| `lsp.rs` | a file listed as a test is analysed with its target's sources |
| `runtime/cute/test.h` | new |
| `cmake/CuteConfig.cmake`, `cmake/CuteTestDiscover.cmake` | `cute_add_test`, discovery, `check` |

## Dependencies on other work

- **Modules:** needed to test library targets.
- **Function types:** a `test fn` passed as a value would escape the placement
  rule, so test helpers cannot be used as values.
- **Generic functions:** a `repr` for a type parameter must pick the printer at
  C++ compile time, which the template overloads allow.
- **Interfaces:** fakes are written as objects implementing an interface. Until
  then, fakes need `override` of a `@virtual` method.
- **Lists of objects in fields:** `repr` of such a list prints each element.

## Risks

1. `std::_Exit` on timeout skips `cleanup` and later tests in a direct run.
2. `stops` runs the code before the block twice. Side effects such as writing
   files repeat. If the child fails before the block, the message must say
   "never reached the block", not "kept running": the child should exit with a
   distinct code. The prototype does not do this yet.
3. A synchronous test that opens a modal dialog hangs until the CTest timeout.
4. `stops` uses `setrlimit`; Windows needs that line guarded. Not tried there.
5. Discovery runs the test binary during the build, which fails when cross
   compiling.
6. Not tried: whether Qt Test skips the test when `init()` fails. Step 3 must
   check it and add an explicit `QTest::currentTestFailed()` guard if not.
7. Widget tests run offscreen; focus and real window manager behaviour are not
   covered.

## Implementation steps

| # | Step | Depends on | Acceptance test |
|---|------|------------|-----------------|
| 1 | Parse, format and check `test` and `assert`; placement rules | none | `tests/fail/assert_in_handler.cute` gives the message; a program with `fn assert()` still passes. |
| 2 | `cute/test.h`, emit one executable, comparison output | 1 | `test "adds" { assert [1, 2] == [1, 3] }` prints `left:  [1, 2]`, `right: [1, 3]`, `Loc: [x_test.cute(1)]`, exit code 1. |
| 3 | `cute_add_test` for an executable target, discovery, `check`, `setup`/`cleanup` | 2 | A project with two tests, one failing: `ctest` reports `1 tests failed out of 2`; `cleanup` output appears for the failing one; a failing `setup` skips the body. |
| 4 | `repr` for structs, enums, maps, sets, nullables, objects | 2 | `assert P(x: 1) == P(x: 2)` prints `P(x: 1)` and `P(x: 2)`. |
| 5 | `async test`, `@timeout`, `test async fn` | 2 | A helper failing after `sleep(10)` reports its own line; `@timeout(300)` awaiting a silent timer prints `timed out after 300 ms`. |
| 6 | `Test.click`, `type`, `key`, `spy` | 3 | The todo example: typing and clicking gives `count == 1`, spy count 1. |
| 7 | `assert stops` | 2 | Index 5 of a one-element list passes; index 0 fails with "kept running"; a failing assert before the block says it was never reached; no `core` file appears. |
| 8 | Tests of library modules and private top-level code | 3, modules steps 4 and 5 | A test calls `private fn normalize` of `Models` and passes; the app calling it still fails. |
| 9 | Language server knows test files | 3 | `test_lsp.py`: definition from a test file lands in the app source; no false "`test` belongs in" error. |
