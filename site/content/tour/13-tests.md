---
title: Tests
summary: test blocks in their own files, run by CTest.
---

A test file holds `test "name" { ... }` blocks. It sees the code of the program
it tests. `assert` fails the test and shows both sides of the comparison.
`Test.tempDir()` gives a fresh folder, so tests leave your files alone.

The program, `main.cute`:

```cute
object TaskStore: QObject {
    var tasks: [String] = []

    fn add(name: String) {
        var title = name
        title.replace("\n", " ")
        tasks.append(title)
    }
}

fn main() {
    let store = TaskStore()
    store.add("buy milk")
    print(store.tasks[0])
}
```

```output
buy milk
```

The test file, `store_test.cute`:

```cute
test "an added task is kept" {
    let store = TaskStore()
    store.add("buy milk")
    assert store.tasks.size() == 1
    assert store.tasks[0] == "buy milk"
}

test "a line break becomes a space" {
    let store = TaskStore()
    store.add("tea\ncoffee")
    assert store.tasks[0] == "tea coffee"
}
```

Register the test file in `CMakeLists.txt`:

```cmake
cmake_minimum_required(VERSION 3.21)
project(todo LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
enable_testing()
qt_add_executable(todo)
cute_target_sources(todo main.cute)
target_link_libraries(todo PRIVATE Qt6::Core)
cute_add_test(todo TARGET todo FILES store_test.cute)
```

Then `cmake --build build --target check` builds and runs them:

```text
    Start 1: todo.store_test.an_added_task_is_kept
1/2 Test #1: todo.store_test.an_added_task_is_kept ..........   Passed    0.02 sec
    Start 2: todo.store_test.a_line_break_becomes_a_space
2/2 Test #2: todo.store_test.a_line_break_becomes_a_space ...   Passed    0.02 sec

100% tests passed, 0 tests failed out of 2
```

## Exercise

Add a test that a new store has no tasks.

```cute
test "a new store is empty" {
    let store = TaskStore()
    assert store.tasks.size() == 0
}
```

With it, the run lists three tests and all pass.
