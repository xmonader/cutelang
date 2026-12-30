#!/usr/bin/env bash
# Installs Cute into a fresh folder under build/ and builds two apps against
# that copy only: examples/06-counter, and apps/habits, whose tests run here.
# Both apps are copied out of the source tree first. The script then checks that
# the installed text files do not name the source folder, and that uninstall
# removes what install put there and nothing else. Run by `make test-install`
# and `make verify`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
unset CUTE_BINDINGS_DIR CUTE_COMPILER
export TMPDIR="$ROOT/build/tmp" QT_QPA_PLATFORM=offscreen CMAKE_BUILD_PARALLEL_LEVEL=3
ulimit -c 0
mkdir -p "$TMPDIR"
WORK="$(mktemp -d "$ROOT/build/test-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

fail() {
  echo "test-install: FAIL: $*" >&2
  exit 1
}

# DESTDIR stages the install in $STAGE; the prefix under it has a space.
STAGE="$WORK/stage"
PREFIX="/opt/cute kit"
DEST="$STAGE$PREFIX"
APPS="$WORK/apps copy"

# A file that install did not put there must survive uninstall.
mkdir -p "$DEST/bin"
echo keep > "$DEST/bin/unrelated-tool"

echo "== make install DESTDIR=stage PREFIX=\"$PREFIX\""
make --no-print-directory -C "$ROOT" install DESTDIR="$STAGE" PREFIX="$PREFIX" \
  > "$WORK/install.log" 2>&1 || { tail -20 "$WORK/install.log"; fail "make install"; }
for rel in bin/cutec include/cute/runtime.h share/cute/bindings/qt6/Cute.qapi \
    lib/cmake/Cute/CuteConfig.cmake; do
  [ -e "$DEST/$rel" ] || fail "install did not put $rel in $DEST"
done

echo "== installing again removes what an earlier version had and this one has not"
touch "$DEST/include/cute/old_part.h"
echo include/cute/old_part.h >> "$DEST/share/cute/install-manifest.txt"
make --no-print-directory -C "$ROOT" install DESTDIR="$STAGE" PREFIX="$PREFIX" \
  > "$WORK/again.log" 2>&1 || { tail -20 "$WORK/again.log"; fail "make install, again"; }
[ ! -e "$DEST/include/cute/old_part.h" ] || fail "a file of an earlier version stayed"

echo "== installed text files name no path of the source folder"
hits="$(grep -rIl -F -- "$ROOT" "$DEST" || true)"
[ -z "$hits" ] || fail "installed text files refer to $ROOT: $hits"

echo "== copy the example and the app with tests out of the source tree"
mkdir -p "$APPS"
cp -R "$ROOT/examples/06-counter" "$APPS/counter"
cp -R "$ROOT/apps/habits" "$APPS/habits"

echo "== cutec finds its bindings without --bindings"
(cd "$APPS/counter" && "$DEST/bin/cutec" check main.cute) > "$WORK/check.log" 2>&1 \
  || { tail -20 "$WORK/check.log"; fail "cutec check of counter without --bindings"; }

build_app() {
  local app="$1" dir="$WORK/build $1"
  cmake -S "$APPS/$app" -B "$dir" -G Ninja -DCMAKE_PREFIX_PATH="$DEST" \
    > "$WORK/$app.configure.log" 2>&1 \
    || { tail -30 "$WORK/$app.configure.log"; fail "configure $app"; }
  cmake --build "$dir" -v > "$WORK/$app.build.log" 2>&1 \
    || { grep -v '^\[' "$WORK/$app.build.log" | tail -30; fail "build $app"; }
  # The build must run the installed cutec and never the one of the source tree.
  grep -qF -- "$DEST/bin/cutec" "$WORK/$app.build.log" || fail "build $app did not run $DEST/bin/cutec"
  grep -qF -- "$ROOT/target" "$WORK/$app.build.log" && fail "build $app ran a cutec of the source tree"
  return 0
}

echo "== build counter and habits against the installed copy"
build_app counter
build_app habits

echo "== habits tests"
ctest --test-dir "$WORK/build habits" --output-on-failure > "$WORK/ctest.log" 2>&1 \
  || { tail -40 "$WORK/ctest.log"; fail "habits tests"; }
grep -qE 'tests passed, 0 tests failed out of [1-9][0-9]*' "$WORK/ctest.log" \
  || { tail -5 "$WORK/ctest.log"; fail "habits ran no tests"; }
tail -3 "$WORK/ctest.log"

echo "== make uninstall"
make --no-print-directory -C "$ROOT" uninstall DESTDIR="$STAGE" PREFIX="$PREFIX" \
  > "$WORK/uninstall.log" 2>&1 || { tail -20 "$WORK/uninstall.log"; fail "make uninstall"; }
files="$(find "$DEST" -type f | sort)"
[ "$files" = "$DEST/bin/unrelated-tool" ] \
  || fail "uninstall left files behind, or removed the unrelated one: $files"
dirs="$(find "$DEST" -mindepth 1 -type d | sort)"
[ "$dirs" = "$DEST/bin" ] || fail "uninstall left directories behind: $dirs"

echo "test-install: ok"
