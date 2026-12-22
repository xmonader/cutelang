#!/usr/bin/env bash
# A breakpoint on a line of a `.cute` file must stop there, show that file and
# print a local variable. Uses the `modules` test program built with -g.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if ! command -v gdb >/dev/null; then echo "skip debugger: gdb is not installed"; exit 0; fi
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
SOURCE="$ROOT/tests/run/values/main.cute"
LINE="$(grep -n 'l.a.x = 100' "$SOURCE" | cut -d: -f1)"

mkdir -p "$ROOT/build/debug-test"
cat >"$ROOT/build/debug-test/CMakeLists.txt" <<CMAKE
cmake_minimum_required(VERSION 3.21)
project(debug_test LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 REQUIRED COMPONENTS Core)
qt_add_executable(debug_test)
cute_target_sources(debug_test "$SOURCE")
target_link_libraries(debug_test PRIVATE Qt6::Core)
CMAKE
cmake -G Ninja -S "$ROOT/build/debug-test" -B "$ROOT/build/debug-test/out" -DCMAKE_PREFIX_PATH="$ROOT/cmake" \
  -DCMAKE_BUILD_TYPE=Debug >"$TMP/build.log" 2>&1 && cmake --build "$ROOT/build/debug-test/out" >>"$TMP/build.log" 2>&1 ||
  { tail -20 "$TMP/build.log"; exit 1; }

DEBUGINFOD_URLS='' timeout 60 gdb -nx -batch -ex 'set breakpoint pending off' -ex "break main.cute:$LINE" -ex run \
  -ex 'print p.x' -ex 'print q.x' "$ROOT/build/debug-test/out/debug_test" >"$TMP/gdb.log" 2>&1
for want in "main.cute:$LINE" 'l.a.x = 100' '$1 = 5' '$2 = 15'; do
  if ! grep -qF -- "$want" "$TMP/gdb.log"; then
    echo "FAIL debugger: no '$want' in:"
    tail -20 "$TMP/gdb.log"
    exit 1
  fi
done
echo "ok   debugger stops at main.cute:$LINE and prints locals"
