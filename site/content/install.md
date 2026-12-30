---
title: Install
summary: Requirements, make install, and a first CMake project.
---

Cute has been tested on Linux only (Ubuntu 26.04 with Qt 6.10.2, GCC 15 and
Clang 21). Windows, macOS and other Qt versions have not been tried.

## What you need

| Tool | Version | Debian or Ubuntu package |
|---|---|---|
| Rust with cargo | 1.96.1; older ones not tried | install with rustup |
| CMake | 3.21 or newer | `cmake` |
| Ninja | 1.13 | `ninja-build` |
| C++20 compiler | g++ 15 or clang 21 tested | `g++` |
| Qt | 6.5 or newer; tested with 6.10.2 | `qt6-base-dev` |
| Qt Quick | only for QML programs | `qt6-declarative-dev` |
| libclang 21 | only to regenerate bindings | `libclang-21-dev` |

The committed bindings describe Qt 6.10.2. Programs with `async fn` use QCoro;
CMake downloads a pinned release when none is installed.

## Build and install

```sh
git clone https://github.com/xmonader/cutelang
cd cutelang
make build
make install PREFIX=$HOME/.local
```

`make build` produces `target/release/cutec`. `make install` copies the compiler,
the runtime headers, the Qt bindings and the CMake package into the prefix.
`make uninstall PREFIX=$HOME/.local` removes them. The default prefix is
`/usr/local`. Details are in
[docs/INSTALL.md](https://github.com/xmonader/cutelang/blob/master/docs/INSTALL.md).

## A first project

Make a folder with these two files. `main.cute`:

```cute
fn main() {
    print("Hello from Cute")
}
```

`CMakeLists.txt`:

```cmake
cmake_minimum_required(VERSION 3.21)
project(hello LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Core)
qt_standard_project_setup()
qt_add_executable(hello)
cute_target_sources(hello main.cute)
target_link_libraries(hello PRIVATE Qt6::Core)
```

Then configure, build and run:

```sh
cmake -G Ninja -B build -DCMAKE_PREFIX_PATH=$HOME/.local
cmake --build build
./build/hello
```

For windows, ask for and link `Qt6::Widgets` in place of `Core`. For programs
with `async fn`, also link `QCoro::Core`.

## Tools

`cutec check FILES` reports errors without writing files. `cutec fmt FILES`
formats. `cutec lsp` is a language server on standard input and output with
diagnostics, go-to-definition and formatting.
