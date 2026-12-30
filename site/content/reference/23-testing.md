---
title: Testing
summary: Test files, test blocks, assert, assert stops, the Test namespace and how tests are built.
---

## Test files

A test file is a `.cute` file listed in `cute_add_test`. `test`, `setup`,
`cleanup` and `assert` mean something only there.

```cmake
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
enable_testing()                          # before cute_add_test
qt_add_executable(todo)
cute_target_sources(todo main.cute)
target_link_libraries(todo PRIVATE Qt6::Widgets)
cute_add_test(todo TARGET todo FILES test/todo_test.cute)
```

```sh
cmake --build build --target check          # build and run every test
ctest --test-dir build -R adds              # tests whose name matches
build/todo.todo_test adds_an_item           # one test without CTest
```

Each file of `FILES` becomes a Qt Test executable `<name>.<file>`. Each `test`
is a CTest test `<name>.<file>.<function>`, where the function name is the test
name with other characters turned into `_`. Tests run with
`QT_QPA_PLATFORM=offscreen` unless the variable is set, and CTest stops one
after 60 s.

```cute error
test "adds" {
    assert 1 + 1 == 2
}

fn main() {}
```

```text
main.cute:1:1: error: `test` belongs in a file listed in `cute_add_test`
  1 | test "adds" {
    | ^^^^^^^^^^^
```

## Forms

| Form | Meaning |
|------|---------|
| `test "name" { }` | one test; the name cannot interpolate |
| `async test "name" { }` | a test that can `await`; 5000 ms limit |
| `@timeout(ms)` | another limit, for an `async test` |
| `setup { }`, `cleanup { }` | at most one of each per file, not `async` |
| `test fn name(..)`, `test async fn` | a helper that may `assert`, only for test code |
| `assert cond`, `assert cond, "note"` | fail the test when false |
| `assert stops("text") { }` | the block must end the program with `text` on stderr |

With this program:

```cute
fn clamp(value: Int, low: Int, high: Int) -> Int {
    if value < low { return low }
    if value > high { return high }
    value
}

fn main() {
    print("{clamp(15, 0, 10)}")
}
```

this test file is accepted:

```cute
test "a value inside the range is kept" {
    assert clamp(4, 0, 10) == 4
}

test "a wrong expectation" {
    assert clamp(15, 0, 10) == 9, "the high end"
}

test "a bad index stops the program" {
    let rows = [1]
    assert stops("outside a list") { print("{rows[5]}") }
}
```

and its second test fails, with this report (the directory is shortened):

```text
FAIL!  : CuteTests::a_wrong_expectation() assert clamp(15, 0, 10) == 9: the high end
   left:  10
   right: 9
   Loc: [/path/to/basics_test.cute(6)]
```

For `== != < <= > >=` at the top of the condition both sides are printed.
Strings are quoted, structs appear as `Name(field: value)`, enum cases as
`Case(field: value)`, maps and sets in key order, objects as
`Type "objectName"`. `==` is the `==` of the program: floats compare exactly.

## Where `assert` is allowed

In the bodies of `test`, `setup`, `cleanup` and `test fn`, and in closures
written there for `map`, `filter` and `sorted`. A failed `assert` leaves by a C++
exception that Qt does not let through its event loop, so it is refused in
handlers, connections, bindings and methods.

## `assert stops`

It starts the executable a second time, runs `setup`, the test up to the block
and then the block, which has to crash. What the test did before the block
happens twice. The block cannot `await`, and `assert stops` cannot be nested or
stand in `setup` or `cleanup`.

## The `Test` namespace

Available in test files without an import. The widget functions need
`import Qt.Widgets`.

| Call | Does |
|------|------|
| `Test.click(w, at: p)`, `Test.doubleClick(w)` | clicks |
| `Test.mousePress`, `Test.mouseRelease`, `Test.mouseMove`, with `at:`, `button:`, `modifiers:` | mouse events |
| `Test.type(w, "text")`, `Test.key(w, Qt.Key_Return)` | keys |
| `Test.spy(obj.signal)` | a `SignalSpy` with `count`, `arg(i, n)`, `wait(ms)`, `clear()` |
| `Test.tempDir()` | a new directory, removed after the test |
| `Test.qml()` | a QML engine for the test, in files that import `Qt.Quick` |

A point is in the widget's coordinates; the default is its middle. A widget
hears a move without a button only after `setMouseTracking(true)`. `await
object.signal` misses a signal emitted before it, so create a spy first, act,
then read `count`.

`Test.qml()` gives a `QmlTest` with `setContextProperty`, `load(module, type)`,
`find(name)`, `findAll`, `exists`, `click`, `type`, `key`, `waitUntil`, `wait`,
`quitRequested` and `grab`. A QML error or warning fails the test.

## Helpers and libraries

`HELPERS` names `.cute` files with types and `test fn` helpers, such as fakes,
shared by the test files of one `cute_add_test` call. `USES` names libraries
whose modules the tests may import. The `.cute` files of the application are
compiled once for all tests of the target; a test file that would need other
C++ for them is refused.

## Limits

- A test of an executable sees what its `.cute` files declare. A test of a
  library with a module name also sees its private top-level declarations. A
  library without a module name cannot be tested.
- C++ sources and `qt_add_resources` files of an executable are not part of its
  tests.
- A test cannot override a method of a library unless it is `@virtual` or a
  requirement of an interface.
- An `async` call that a test does not `await` can fail after the test ended.
- The list of tests is made by running the executable after each build, so it
  does not work when cross compiling.
