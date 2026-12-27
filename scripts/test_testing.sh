#!/usr/bin/env bash
# Builds tests/testing, whose tests are partly meant to fail, runs them with CTest
# and compares the output with tests/testing/expected.txt. CUTE_BLESS=1 rewrites
# that file. CUTE_CXX picks the C++ compiler, CUTE_JOBS the number of jobs.
set -uo pipefail
ulimit -c 0
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/tests/testing"
BUILD="$ROOT/build/testing-$(basename "${CUTE_CXX:-default}")"
JOBS="${CUTE_JOBS:-8}"
LOG="$(mktemp)"
ACTUAL="$(mktemp)"
trap 'rm -f "$LOG" "$ACTUAL"' EXIT

flags=(-G Ninja -DCMAKE_PREFIX_PATH="$ROOT/cmake" -DCMAKE_CXX_FLAGS="-Wall -Wextra -Werror")
[ -n "${CUTE_CXX:-}" ] && flags+=(-DCMAKE_CXX_COMPILER="$CUTE_CXX")
if ! cmake -S "$SRC" -B "$BUILD" "${flags[@]}" >"$LOG" 2>&1 || ! cmake --build "$BUILD" -j"$JOBS" >>"$LOG" 2>&1; then
  grep -E 'error|warning|FAILED:' "$LOG" | grep -v '^/usr/bin' | cut -c1-400 | head -40
  exit 1
fi

rm -f "$BUILD/second-run-marker"
# Banners, times and addresses change from run to run; paths differ from tree to tree.
ctest --test-dir "$BUILD" --output-on-failure 2>&1 |
  sed -E -e "s|$SRC/||g" -e "s|$BUILD/|<build>/|g" \
    -e '/^(\*{5,}|Config:|Totals:|Test project|Total Test time)/d' \
    -e '/^ +Start +[0-9]+:/d' -e 's/ +[0-9.]+ sec$//' -e 's/^ *[0-9]+\/[0-9]+ Test +#[0-9]+: //' \
    -e 's/\(0x[0-9a-f]+\)/(0x0)/g' \
    -e '/^(PASS   :|Errors while running CTest|Output from these tests|Use "--rerun)/d' \
    -e 's/ \.{2,} */ /' -e 's/^[[:space:]]+[0-9]+ - (.*) \((.*)\)$/  - \1 (\2)/' \
    >"$ACTUAL"

[ "${CUTE_BLESS:-0}" = 1 ] && cp "$ACTUAL" "$SRC/expected.txt"
fail=0
diff -u "$SRC/expected.txt" "$ACTUAL" || { echo "testing: output differs"; fail=1; }
dumps="$(find "$BUILD" "$SRC" \( -name core -o -name 'core.[0-9]*' \) -type f)"
if [ -n "$dumps" ]; then echo "testing: crash dumps were left behind: $dumps"; fail=1; fi
[ "$fail" = 0 ] && echo "ok   testing"
exit $fail
