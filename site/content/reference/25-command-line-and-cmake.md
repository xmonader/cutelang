---
title: cutec and CMake
summary: The commands and options of cutec, exit codes, and the CMake functions and variables.
---

## `cutec`

```text
cutec compile <file.cute>... [--test FILE] [--helper FILE] --out-dir DIR [--bindings DIR] [--checked]
              [--for-tests | --tests-only]
cutec check <file.cute>... [--bindings DIR]
cutec compile --manifest FILE --out-dir DIR [--bindings DIR] [--checked]
cutec check --manifest FILE [--bindings DIR]
cutec fmt [--check] <file.cute>...
cutec lsp [--bindings DIR]
```

All files of one command form one module. `cutec --help` prints this.

| Command or option | Does |
|-------------------|------|
| `compile` | writes `NAME.cute.h` and `NAME.cute.cpp` for each file into `--out-dir` |
| `check` | checks and prints the messages without writing |
| `fmt` | rewrites files in place; with `--check` it lists files that would change |
| `lsp` | language server on stdin and stdout: diagnostics, go to definition, formatting |
| `--test FILE` | adds a file of tests; `fn main` is left out |
| `--helper FILE` | adds test code without tests of its own |
| `--for-tests` | compiles the program as its tests link it, without `fn main` |
| `--tests-only` | writes only the test files, against a `--for-tests` build |
| `--manifest FILE` | names the files and modules used, as CMake writes it |
| `--bindings DIR` | the directory of `.qapi` files |
| `--checked` | run-time checks for integer narrowing and a report of leaked class instances |

The bindings are found in `$CUTE_BINDINGS_DIR`, else in `../share/cute/bindings/qt6`
next to an installed `cutec`, else in `bindings/qt6` of the source tree that
holds `target/<profile>/cutec`.

| Exit code | Meaning |
|-----------|---------|
| 0 | no problem |
| 1 | the program has errors, or `fmt --check` found files to change |
| 2 | wrong usage, or a file could not be read or written |

Messages have the form `file:line:column: error: text`, followed by the line and
a caret. A lexical or syntax error stops the file at the first one.

## CMake

`find_package(Cute REQUIRED)` with `CMAKE_PREFIX_PATH` pointing at an install,
or at the source tree's `cmake` directory.

```text
cute_target_sources(<target> [MODULE <Name>] <file.cute>... [USES <library>...])

cute_add_test(<name> TARGET <target> FILES <test.cute>...
              [HELPERS <file.cute>...] [USES <library>...])
```

`cute_target_sources` runs `cutec` when a source changes and adds the generated
files to the target. It requires C++20 and passes `-fwrapv` to GCC and Clang.
`MODULE` is for libraries only, and names the module (see
[Modules](../reference/21-modules.md)). `USES` lists libraries whose modules the
files may `import`, and links them.

`cute_add_test` makes a Qt Test executable and CTest tests for each test file
(see [Testing](../reference/23-testing.md)). Call it after `enable_testing()`,
`target_link_libraries` and `qt_add_qml_module`. The target `check` builds and
runs all tests.

| Variable | Default | Effect |
|----------|---------|--------|
| `CUTE_CHECKED` | `OFF` | compile with `--checked` |
| `CUTE_PRECOMPILE_HEADERS` | `ON` | precompile `cute/runtime.h` for targets with four files or more |
| `CUTE_COMPILER` | found | the `cutec` to run |

A minimal project:

```cmake
cmake_minimum_required(VERSION 3.21)
project(hello LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core)
qt_standard_project_setup(REQUIRES 6.5)
qt_add_executable(hello)
cute_target_sources(hello main.cute)
target_link_libraries(hello PRIVATE Qt6::Core)
```

Name the Qt library of every module the program imports, such as `Qt6::Widgets`
or `Qt6::Sql`. A program with `async fn` needs QCoro, which the build downloads
when it is not installed. Only Linux with Qt 6.10.2 has been tested, with GCC 15
and Clang 21.
