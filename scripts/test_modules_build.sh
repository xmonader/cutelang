#!/usr/bin/env bash
# What a multi-module build recompiles: a copy of examples/15-modules, edited.
# A body edit in a library rebuilds no object of an importer; a change to a
# public signature rebuilds what uses it. CUTE_JOBS sets the number of jobs.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$ROOT/build/modules-rebuild"
JOBS="${CUTE_JOBS:-8}"
LIB="$WORK/src/catalog/catalog.cute"

rm -rf "$WORK" && mkdir -p "$WORK" && cp -r "$ROOT/examples/15-modules" "$WORK/src" || exit 1
build() {
  if ! cmake --build "$WORK/build" -j"$JOBS" >"$WORK/log" 2>&1; then
    echo "modules: build failed:"
    grep -E 'error|FAILED:' "$WORK/log" | cut -c1-300 | head -20
    exit 1
  fi
}
# The objects compiled from Cute files by the last build.
objects() { sed -n 's/.*Building CXX object .*cute_gen\/\(.*\)\.cpp\.o$/\1/p' "$WORK/log" | sort | tr '\n' ' '; }
expect() { # what wanted
  if [ "$(objects)" != "$2" ]; then
    echo "FAIL modules: after $1, rebuilt: $(objects)"
    echo "  expected: $2"
    exit 1
  fi
  echo "ok   modules: $1"
}

cmake -S "$WORK/src" -B "$WORK/build" -G Ninja -DCMAKE_PREFIX_PATH="$ROOT/cmake" >"$WORK/log" 2>&1 ||
  { cat "$WORK/log"; exit 1; }
build
build
expect "nothing changed" ""
sed -i 's/        let wanted = normalize(name)/&\n        print("looking")/' "$LIB"
build
expect "a body edit in a library" "catalog/Catalog.catalog.cute "
sed -i 's/fn find(name: String) -> Product? {/fn find(name: String, strict: Bool = true) -> Product? {/' "$LIB"
build
if ! objects | grep -q 'checkout/Checkout.basket.cute' || ! objects | grep -q 'modules/main.cute'; then
  echo "FAIL modules: a signature edit did not rebuild the importers: $(objects)"
  exit 1
fi
echo "ok   modules: a signature edit rebuilds what uses it"
rm -rf "$WORK"
