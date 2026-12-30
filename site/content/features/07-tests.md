---
title: Tests
summary: test blocks, assert that shows both sides, and helpers for widgets and signals.
---

Tests are Cute files listed in `cute_add_test`. Each file becomes a Qt Test
program and each `test` a CTest test, run with the offscreen platform. `assert`
reports both sides of a comparison and the line. `setup` and `cleanup` run
around each test, and `async test` can `await`. The `Test` namespace drives
widgets: `Test.type`, `Test.click`, `Test.tempDir` and more.

```cmake
enable_testing()
cute_add_test(todo TARGET todo FILES test/todo_test.cute)
```

```cute
fn clamp(value: Int, low: Int, high: Int) -> Int {
    if value < low {
        return low
    }
    if value > high {
        return high
    }
    value
}

fn main() { }
```

```cute
test "a value outside the range moves to the nearest end" {
    assert clamp(15, 0, 10) == 10
    assert clamp(-3, 0, 10) == 0
}
```

```sh
cmake --build build --target check
ctest --test-dir build -R range
```

The [tour step on tests](../tour/13-tests.md) shows a run and its output. A
`test` block in a program file does not compile:

```cute error
test "adds" {
    assert 1 + 1 == 2
}

fn main() { }
```

```text
main.cute:1:1: error: `test` belongs in a file listed in `cute_add_test`
  1 | test "adds" {
    | ^^^^^^^^^^^
```
