#!/usr/bin/env bash
# The programs in tests/leaks under AddressSanitizer with the leak check on. The
# canary leaks on purpose and must be reported, or a clean run means nothing.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export QT_QPA_PLATFORM=offscreen
ulimit -c 0
JOBS="${CUTE_JOBS:-8}"
BUILD="$ROOT/build/leaks"
LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT
fail=0

flags="-Wall -Wextra -Werror -g1 -fsanitize=address,undefined -fno-sanitize=null -fno-sanitize-recover=undefined"
if ! cmake -G Ninja -S "$ROOT/tests/leaks" -B "$BUILD" -DCMAKE_PREFIX_PATH="$ROOT/cmake" -DCMAKE_CXX_FLAGS="$flags" \
  >"$LOG" 2>&1 || ! cmake --build "$BUILD" -j"$JOBS" >>"$LOG" 2>&1; then
  grep -E 'error|FAILED:' "$LOG" | cut -c1-300 | head -40
  exit 1
fi

export ASAN_OPTIONS=detect_leaks=1
for dir in "$ROOT"/tests/leaks/*/; do
  name="$(basename "$dir")"
  out="$(cd "$dir" && timeout 600 "$BUILD/leak_$name" 2>"$LOG")"
  rc=$?
  if [ "$name" = canary ]; then
    if grep -q 'LeakSanitizer: detected memory leaks' "$LOG"; then
      echo "ok   canary: its leak is reported"
    else
      echo "FAIL canary: the leak check reports nothing"
      fail=1
    fi
  elif [ "$rc" -ne 0 ] || [ "$out" != "$(cat "$dir/expected.txt")" ]; then
    echo "FAIL $name: exit code $rc"
    echo "$out" | diff "$dir/expected.txt" - | head -10
    grep -E 'SUMMARY|cute:|ERROR' "$LOG" | head -10
    grep -m3 -A8 '^Direct leak' "$LOG"
    fail=1
  else
    echo "ok   $name"
  fi
done
rm -rf "$BUILD"
exit $fail
