#!/usr/bin/env bash
# Build all examples and the programs in tests/run and tests/qml in one Ninja build, run them
# in parallel, and compare stdout with expected.txt (and
# `exitcode`, default 0; `expected.err` holds text stderr must contain). 01-hello is also built on its own, the way a user
# would, to check that an example directory is a complete project.
# CUTE_CXX picks the C++ compiler, CUTE_JOBS the number of parallel jobs,
# CUTE_CHECKED=1 builds with `cutec --checked`, CUTE_SANITIZE=1 with the address
# and undefined-behaviour sanitizers (without `null`, which Qt's own headers trip).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CHECKED="${CUTE_CHECKED:-0}"
VARIANT="$(basename "${CUTE_CXX:-default}")"
[ "$CHECKED" = 1 ] && VARIANT="$VARIANT-checked"
CXXFLAGS="-Wall -Wextra -Werror"
if [ "${CUTE_SANITIZE:-0}" = 1 ]; then
  VARIANT="$VARIANT-sanitize"
  CXXFLAGS="$CXXFLAGS -g1 -fsanitize=address,undefined -fno-sanitize=null -fno-sanitize-recover=undefined"
  # Qt itself keeps memory until exit.
  export ASAN_OPTIONS=detect_leaks=0
fi
BUILD="$ROOT/build/examples-$VARIANT"
JOBS="${CUTE_JOBS:-8}"
LOGS="$(mktemp -d)"
trap 'rm -rf "$LOGS"' EXIT

flags=(-G Ninja -DCMAKE_PREFIX_PATH="$ROOT/cmake" -DCMAKE_CXX_FLAGS="$CXXFLAGS" -DCUTE_CHECKED="$CHECKED")
[ -n "${CUTE_CXX:-}" ] && flags+=(-DCMAKE_CXX_COMPILER="$CUTE_CXX")

build() { # source-dir build-dir jobs log
  if ! cmake -S "$1" -B "$2" "${flags[@]}" >"$4" 2>&1 || ! cmake --build "$2" -j"$3" -- -k 0 >>"$4" 2>&1; then
    echo "build of $1 failed:"
    grep -E 'error|warning|undefined|FAILED:' "$4" | grep -v '^/usr/bin' | cut -c1-400 | head -60
    return 1
  fi
}

run_one() { # name dir exe
  local dir="$2" args=() rc want=0
  if [ ! -x "$3" ]; then echo "$1: no executable"; return 1; fi
  if [ -f "$dir/checked-only" ] && [ "$CHECKED" != 1 ]; then echo "$1 skipped, needs CUTE_CHECKED=1"; return 0; fi
  if [ -f "$dir/args" ]; then read -r -a args <"$dir/args"; fi
  if [ -f "$dir/exitcode" ]; then want="$(cat "$dir/exitcode")"; fi
  # The shell's own "Aborted" notice is noise; the program's stderr is kept.
  (ulimit -c 0; cd "$dir" && QT_QPA_PLATFORM=offscreen timeout 60 "$3" "${args[@]}" >"$LOGS/$1.out" 2>"$LOGS/$1.err") 2>/dev/null
  rc=$?
  if [ -f "$dir/expected.err" ] && ! grep -qF -f "$dir/expected.err" "$LOGS/$1.err"; then
    echo "$1: expected this on stderr:"; cat "$dir/expected.err"; echo "got:"; cat "$LOGS/$1.err"; return 1
  fi
  if ! diff -u "$dir/expected.txt" "$LOGS/$1.out"; then echo "$1: output mismatch"; cat "$LOGS/$1.err"; return 1; fi
  if [ "$rc" -ne "$want" ]; then echo "$1: exit code $rc, expected $want"; cat "$LOGS/$1.err"; return 1; fi
  echo "$1 ok"
}

# Test executables are called `<name>.<file>`.
find_exe() { find "$1" -maxdepth 1 -type f -executable ! -name '*.*' 2>/dev/null | head -1; }

build "$ROOT/examples/01-hello" "$BUILD-standalone" 1 "$LOGS/standalone.log" >"$LOGS/standalone.msg" &
standalone=$!
fail=0
build "$ROOT/examples" "$BUILD" "$JOBS" "$LOGS/build.log" || fail=1
if ! wait "$standalone"; then cat "$LOGS/standalone.msg"; fail=1; fi
[ "$fail" = 0 ] || exit 1

# The tests the examples come with.
if ! (ulimit -c 0; ctest --test-dir "$BUILD" -j"$JOBS" --output-on-failure >"$LOGS/ctest.log" 2>&1); then
  cat "$LOGS/ctest.log"
  fail=1
else
  grep 'tests passed' "$LOGS/ctest.log"
fi

names=()
start() { # name dir exe
  names+=("$1")
  (run_one "$@" >"$LOGS/$1.log" 2>&1; echo $? >"$LOGS/$1.rc") &
}
for dir in "$ROOT"/examples/[0-9]*/; do
  name="$(basename "$dir")"
  start "$name" "$dir" "$(find_exe "$BUILD/$name")"
done
for dir in "$ROOT"/tests/run/*/; do
  name="run_$(basename "$dir")"
  # A program whose Qt module is not installed is not built; say so.
  if why="$(grep -m1 "^$name: " "$BUILD/cute_skipped.txt")"; then
    echo "$name skipped, ${why#*: }"
    continue
  fi
  start "$name" "$dir" "$BUILD/tests_run/$name"
done
for dir in "$ROOT"/tests/qml/*/; do
  name="$(basename "$dir")"
  start "qml_$name" "$dir" "$BUILD/tests_run/qml/$name/qml_$name"
done
# The QML example again, with the two CMake calls in the other order.
start qml_order "$ROOT/examples/09-qml-counter" "$BUILD/tests_run/qml_order/qml_order"
wait
for name in "${names[@]}"; do
  cat "$LOGS/$name.log"
  [ "$(cat "$LOGS/$name.rc")" = 0 ] || fail=1
done
exit $fail
