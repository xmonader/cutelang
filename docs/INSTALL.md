# Installing Cute

`make install` copies the compiler, the runtime headers, the Qt bindings and
the CMake package into one prefix. A CMake project then finds Cute with
`-DCMAKE_PREFIX_PATH=<prefix>` and needs nothing from the source folder.

Only Linux with Qt 6.10.2 has been tested. The commands in this file were run
on Ubuntu 26.04 with the packages named below. A command that needs root is
marked "not run", and so is one that would write into a home folder.

## What you need

| Tool | Version here | Debian or Ubuntu package |
|------|--------------|--------------------------|
| Rust, with cargo | rustc and cargo 1.96.1 from rustup | none: rustup. The distribution's `cargo` package (1.93.1 here) was not tried. |
| CMake | 3.21 or newer; 4.2.3 here | `cmake` |
| Ninja | 1.13.2 | `ninja-build` (the commands below use `-G Ninja`) |
| C++20 compiler | g++ 15.2 | `g++` |
| Qt | 6.5 or newer; 6.10.2 here | `qt6-base-dev` (Core, Gui, Widgets; `moc` is in `qt6-base-dev-tools`) |
| Qt Quick | same as Qt | `qt6-declarative-dev`, needed only for QML apps such as `apps/habits` |
| libclang | 21 | `libclang-21-dev`, needed only for `make bindings` |

Qt 6.5 is the minimum that the examples and `apps/habits` ask for. The
committed bindings describe Qt 6.10.2.

QCoro is needed only by programs with `async fn`. When CMake does not find an
installed QCoro, it downloads a pinned release and builds it.

Packages on this machine were checked with `apt-cache policy` and `dpkg -S`.

## Build

```
make build
```

This runs `cargo build --release` and produces `target/release/cutec`. Cargo
downloads the crates listed in `Cargo.lock` the first time.

## Install

```
sudo make install                 # not run here: needs root
make install PREFIX=$HOME/.local  # not run here: writes into a home folder
```

The default prefix is `/usr/local`. `make install` does not build, so run
`make build` first as your own user, then install as root.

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
make install DESTDIR=/path/to/stage PREFIX=/opt/cute   # not run here, see below
```

The files then sit in `/path/to/stage/opt/cute`. Point CMake at that folder,
`-DCMAKE_PREFIX_PATH=/path/to/stage/opt/cute`.

The two commands with a home or stage folder above were not run. In their
place, folders under the worktree's `build/` received `make install
PREFIX=<worktree>/build/doc-prefix` and `make install
DESTDIR=<worktree>/build/doc-stage PREFIX=/opt/cute`. The counter program
below built against each of them.

## Uninstall

```
make uninstall PREFIX=$HOME/.local   # not run here: writes into a home folder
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
cmake -G Ninja -B build -DCMAKE_PREFIX_PATH=$HOME/.local   # not run here: home prefix
cmake --build build
./build/counter
```

The build that was run used `-DCMAKE_PREFIX_PATH=<worktree>/build/doc-prefix`,
the install that `make install PREFIX=...` wrote. Without a display, set
`QT_QPA_PLATFORM=offscreen`. With that setting the program ran until a
3-second `timeout` stopped it, and it did not exit with an error.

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

Cute is under the MIT license, see `LICENSE`. Qt and QCoro have their own
licenses; the README says what they are.
