#!/usr/bin/env bash
# Build all examples in one Ninja build, run them in parallel, and compare
# stdout with expected.txt. 01-hello is also built on its own, the way a user
# would, to check that an example directory is a complete project.
# CUTE_CXX picks the C++ compiler, CUTE_JOBS the number of parallel jobs,
# CUTE_CHECKED=1 builds with `cutec --checked`.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CHECKED="${CUTE_CHECKED:-0}"
VARIANT="$(basename "${CUTE_CXX:-default}")"
[ "$CHECKED" = 1 ] && VARIANT="$VARIANT-checked"
BUILD="$ROOT/build/examples-$VARIANT"
JOBS="${CUTE_JOBS:-8}"
LOGS="$(mktemp -d)"
trap 'rm -rf "$LOGS"' EXIT

flags=(-G Ninja -DCMAKE_PREFIX_PATH="$ROOT/cmake" -DCMAKE_CXX_FLAGS="-Wall -Wextra -Werror" -DCUTE_CHECKED="$CHECKED")
[ -n "${CUTE_CXX:-}" ] && flags+=(-DCMAKE_CXX_COMPILER="$CUTE_CXX")

build() { # source-dir build-dir jobs log
  if ! cmake -S "$1" -B "$2" "${flags[@]}" >"$4" 2>&1 || ! cmake --build "$2" -j"$3" >>"$4" 2>&1; then
    echo "build of $1 failed:"
    tail -80 "$4"
    return 1
  fi
}

run_one() { # name exe
  local dir="$ROOT/examples/$1" args=() rc
  if [ ! -x "$2" ]; then echo "$1: no executable"; return 1; fi
  if [ -f "$dir/args" ]; then read -r -a args <"$dir/args"; fi
  (cd "$dir" && QT_QPA_PLATFORM=offscreen timeout 60 "$2" "${args[@]}" >"$LOGS/$1.out" 2>"$LOGS/$1.err")
  rc=$?
  if [ "$rc" -ne 0 ]; then echo "$1: exit code $rc"; cat "$LOGS/$1.err"; return 1; fi
  if ! diff -u "$dir/expected.txt" "$LOGS/$1.out"; then echo "$1: output mismatch"; return 1; fi
  echo "$1 ok"
}

find_exe() { find "$1" -maxdepth 1 -type f -executable 2>/dev/null | head -1; }

build "$ROOT/examples/01-hello" "$BUILD-standalone" 1 "$LOGS/standalone.log" >"$LOGS/standalone.msg" &
standalone=$!
fail=0
build "$ROOT/examples" "$BUILD" "$JOBS" "$LOGS/build.log" || fail=1
if ! wait "$standalone"; then cat "$LOGS/standalone.msg"; fail=1; fi
[ "$fail" = 0 ] || exit 1

names=()
for dir in "$ROOT"/examples/[0-9]*/; do names+=("$(basename "$dir")"); done
for name in "${names[@]}"; do
  (run_one "$name" "$(find_exe "$BUILD/$name")" >"$LOGS/$name.log" 2>&1; echo $? >"$LOGS/$name.rc") &
done
wait
for name in "${names[@]}"; do
  cat "$LOGS/$name.log"
  [ "$(cat "$LOGS/$name.rc")" = 0 ] || fail=1
done
exit $fail
