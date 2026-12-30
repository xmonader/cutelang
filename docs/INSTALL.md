# Installing Cute

`make install` copies the compiler, the runtime headers, the Qt bindings and
the CMake package into one prefix. A CMake project then finds Cute with
`-DCMAKE_PREFIX_PATH=<prefix>` and needs nothing from the source folder.

Only Linux with Qt 6.10.2 has been tested (Ubuntu 26.04). Windows, macOS and
other versions of Qt have not been tried.

## What you need

| Tool | Version | Debian or Ubuntu package |
|------|--------------|--------------------------|
| Rust, with cargo | rustc and cargo 1.96.1; older ones not tried | none: install it with rustup |
| CMake | 3.21 or newer; tested with 4.2.3 | `cmake` |
| Ninja | 1.13.2 | `ninja-build` (the commands below use `-G Ninja`) |
| C++20 compiler | g++ 15.2 | `g++` |
| Qt | 6.5 or newer; tested with 6.10.2 | `qt6-base-dev` (Core, Gui, Widgets; `moc` is in `qt6-base-dev-tools`) |
| Qt Quick | same as Qt | `qt6-declarative-dev`, needed only for QML apps such as `apps/habits` |
| libclang | 21 | `libclang-21-dev`, needed only for `make bindings` |

Qt 6.5 is the minimum that the examples and `apps/habits` ask for. The
committed bindings describe Qt 6.10.2.

QCoro is needed only by programs with `async fn`. When CMake does not find an
installed QCoro, it downloads a pinned release and builds it.

## Build

```
make build
```

This runs `cargo build --release` and produces `target/release/cutec`. Cargo
downloads the crates listed in `Cargo.lock` the first time.

## Install

```
make install PREFIX=$HOME/.local   # for you alone, no root needed
sudo make install                  # for everyone, in /usr/local
```

The default prefix is `/usr/local`. `make install` does not build, so run
`make build` first as your own user. Installing a newer version over an older
one also removes the files that the newer one no longer has.

To type `cutec` without its path, `$HOME/.local/bin` has to be in your `PATH`.

| Path under the prefix | What it is |
|-----------------------|------------|
| `bin/cutec` | the compiler |
| `include/cute/*.h` | the runtime headers that generated code includes |
| `share/cute/bindings/qt6/*.qapi` | the Qt bindings; `cutec` reads them when `--bindings` is not given |
| `lib/cmake/Cute/` | `CuteConfig.cmake`, `CuteTest.cmake`, `CuteTestDiscover.cmake`, `modules/FindQCoro6.cmake` |
| `share/cute/install-manifest.txt` | the files that install wrote; `make uninstall` reads it |

`cute-bindgen`, the examples, the tests and the documents are not installed.

`DESTDIR` is put in front of the prefix, for a package build that stages the
files first:

```
make install DESTDIR=/path/to/stage PREFIX=/opt/cute
```

The files then sit in `/path/to/stage/opt/cute`. Point CMake at that folder,
`-DCMAKE_PREFIX_PATH=/path/to/stage/opt/cute`.

## Uninstall

```
make uninstall PREFIX=$HOME/.local
```

Uninstall removes the files listed in the manifest, then the directories of
those files that are now empty. The prefix folder itself stays, and so does
any file that install did not write.

## Use from a CMake project

This project is the counter program of the README. Put these two files in one
folder.

`main.cute`:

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

`CMakeLists.txt`:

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

Configure, build and run it:

```
cmake -G Ninja -B build -DCMAKE_PREFIX_PATH=$HOME/.local
cmake --build build
./build/counter
```

For a prefix that CMake searches by itself, such as `/usr/local`, leave
`-DCMAKE_PREFIX_PATH` out.

## Check the install

```
make test-install
```

It installs to a folder under `build/`, with a space in the prefix, and builds
`examples/06-counter` and `apps/habits` against that copy only. It runs the
tests of `apps/habits`, checks that no installed text file names the source
folder, then uninstalls and checks that nothing is left. `make verify` runs it
too.

## License

Cute is under the MIT license, see [LICENSE](../LICENSE). Qt and QCoro have their own
licenses; the README says what they are.
