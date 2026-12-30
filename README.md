# Cute

Cute is a small language for Qt 6. Objects, properties, signals, object trees
and property bindings are part of the syntax, the compiler checks null safety
and object ownership, and the output is ordinary C++ that any CMake project
with Qt can build.

The website, with a tour and screenshots: https://xmonader.github.io/cutelang/

```cute
import Qt.Widgets

object Counter: QWidget {
    prop count: Int = 0

    tree {
        QVBoxLayout {
            QLabel { text: "Count: {count}" }
            QPushButton {
                text: "Increment"
                enabled: count < 10
                on clicked { count += 1 }
            }
        }
    }
}

fn main(args: [String]) -> Int {
    let app = QApplication(args)
    let win = Counter()
    win.show()
    app.exec()
}
```

## Building a program

You need Rust, CMake 3.21, Ninja, a C++20 compiler and Qt 6.5 or newer. The
committed bindings describe Qt 6.10.2; `make bindings` regenerates them for the
installed version and needs libclang.

```
make build
```

A project that uses Cute has a `CMakeLists.txt` like this one:

```cmake
cmake_minimum_required(VERSION 3.21)
project(counter LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Widgets)
qt_standard_project_setup()
qt_add_executable(counter)
cute_target_sources(counter main.cute)
target_link_libraries(counter PRIVATE Qt6::Widgets)
```

```
cmake -G Ninja -B build -DCMAKE_PREFIX_PATH=/path/to/cutelang/cmake
cmake --build build
```

To build against an installed copy instead, run
`make install PREFIX=/path/to/prefix` and give
`-DCMAKE_PREFIX_PATH=/path/to/prefix`.
[docs/INSTALL.md](docs/INSTALL.md) has the steps, the uninstall and a complete
project.

Add `-DCUTE_CHECKED=ON` to stop at the first use of a deleted object or an `Int`
that does not fit the `int` a Qt function takes. Programs with `async fn` link
`QCoro::Core` as well; see `examples/11-async`. CMake downloads a pinned QCoro
when none is installed.

## Testing

Put tests in `.cute` files and list them in the CMakeLists.txt:

```cmake
enable_testing()
cute_add_test(todo TARGET todo FILES test/todo_test.cute)
```

```cute
test "adds an item" {
    let w = TodoWindow()
    Test.type(w.input, "milk")
    Test.click(w.addButton)
    assert w.list.count == 1
}
```

```
cmake --build build --target check
```

A failing `assert` shows both sides of the comparison and the `.cute` line, and
`ctest` names the test. `examples/07-todo/test/todo_test.cute` is a file to copy;
`docs/SYNTAX.md` describes `async test`, `setup`, `assert stops` and the widget
and signal helpers. Tests are built on Qt Test, so Qt's Test module is needed.

## Tools

`cutec check FILES` reports errors without writing anything (`--test FILE` adds a
test file), `cutec fmt FILES`
formats, and `cutec lsp` is a language server on stdin and stdout with
diagnostics, go-to-definition and formatting.

## Documentation

`docs/SYNTAX.md` is the language reference, `docs/DESIGN.md` explains the
ownership model and the compiler, and `examples/` has sixteen programs in
increasing difficulty. `make verify` runs every test.

[docs/INSTALL.md](docs/INSTALL.md) covers the requirements, installing and
uninstalling, and using an install from CMake. [docs/TUTORIAL.md](docs/TUTORIAL.md)
and [docs/GUIDE.md](docs/GUIDE.md) are the tutorial and the guide.

## License

Cute is free software under the MIT license; see [LICENSE](LICENSE).

Qt and QCoro have their own licenses, and Cute does not change them. The
Qt base modules are under LGPL 3 or GPL 2, and some modules under GPL 3 with
the Qt exception; `/usr/share/doc/qt6-base-dev/copyright` lists them on Debian
and Ubuntu. QCoro, which programs
with `async fn` link, is under the MIT license; its text is in the `LICENSE`
file of its source tree.
