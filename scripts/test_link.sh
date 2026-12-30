#!/usr/bin/env bash
# A program that uses a Qt module without linking its library gets a message
# that names the library, and not a page of undefined references. Run by
# `make testing` and `make verify`.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$ROOT/build/link-message"
JOBS="${CUTE_JOBS:-8}"
rm -rf "$WORK" && mkdir -p "$WORK/src" || exit 1

cat >"$WORK/src/CMakeLists.txt" <<'CMAKE'
cmake_minimum_required(VERSION 3.21)
project(link_message LANGUAGES CXX)
find_package(Cute REQUIRED)
find_package(Qt6 6.5 REQUIRED COMPONENTS Core Sql)
qt_standard_project_setup(REQUIRES 6.5)
qt_add_executable(app)
cute_target_sources(app main.cute)
target_link_libraries(app PRIVATE Qt6::Core ${WITH})
CMAKE
cat >"$WORK/src/main.cute" <<'CUTE'
import Qt.Sql

fn main(args: [String]) {
    let app = QCoreApplication(args)
    print("{QSqlDatabase.drivers().size() > 0}")
}
CUTE

cmake -S "$WORK/src" -B "$WORK/build" -G Ninja -DCMAKE_PREFIX_PATH="$ROOT/cmake" >"$WORK/log" 2>&1 ||
  { cat "$WORK/log"; exit 1; }
if cmake --build "$WORK/build" -j"$JOBS" >"$WORK/log" 2>&1; then
  echo "FAIL link: the program built without Qt6::Sql"; exit 1
fi
want="this file uses Qt.Sql: add Qt6::Sql to target_link_libraries"
if ! grep -qF -- "$want" "$WORK/log"; then
  echo "FAIL link: no message: $want"; grep -E 'error|undefined' "$WORK/log" | cut -c1-300 | head -5; exit 1
fi
echo "ok   link: a missing Qt6::Sql is named"
cmake -S "$WORK/src" -B "$WORK/build" -DWITH=Qt6::Sql >"$WORK/log" 2>&1 &&
  cmake --build "$WORK/build" -j"$JOBS" >"$WORK/log" 2>&1 ||
  { echo "FAIL link: with Qt6::Sql"; grep -E 'error' "$WORK/log" | head -5; exit 1; }
echo "ok   link: the program builds with Qt6::Sql"
rm -rf "$WORK"
