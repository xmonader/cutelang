# Cute

Cute is a small language for Qt 6. Objects, properties, signals, object trees
and property bindings are part of the syntax, the compiler checks null safety
and object ownership, and the output is ordinary C++ that any CMake project
with Qt can build.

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

Add `-DCUTE_CHECKED=ON` to stop at the first use of a deleted object or an `Int`
that does not fit the `int` a Qt function takes. Programs with `async fn` link
`QCoro::Core` as well; see `examples/11-async`. CMake downloads a pinned QCoro
when none is installed.

## Tools

`cutec check FILES` reports errors without writing anything, `cutec fmt FILES`
formats, and `cutec lsp` is a language server on stdin and stdout with
diagnostics, go-to-definition and formatting.

## Documentation

`docs/SYNTAX.md` is the language reference, `docs/DESIGN.md` explains the
ownership model and the compiler, and `examples/` has eleven programs in
increasing difficulty. `make verify` runs every test.
