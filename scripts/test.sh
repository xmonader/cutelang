#!/usr/bin/env bash
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CUTEC="$ROOT/target/release/cutec"
BINDINGS="$ROOT/bindings/qt6"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fail=0

for f in "$ROOT"/examples/fail/*.cute; do
  base="$(basename "$f")"
  expected="$(sed -n 's/.*\/\/ error: //p' "$f" | head -1)"
  line="$(grep -n '// error: ' "$f" | head -1 | cut -d: -f1)"
  out="$TMP/$base.out"
  "$CUTEC" compile "$f" --out-dir "$TMP/out" --bindings "$BINDINGS" >"$out" 2>&1
  rc=$?
  first="$(head -1 "$out")"
  if [ "$rc" -eq 0 ]; then
    echo "FAIL $base: compiled successfully"
    fail=1
    continue
  fi
  if [[ "$first" != *":$line:"* ]] || [[ "$first" != *"$expected"* ]]; then
    echo "FAIL $base: expected line $line containing: $expected"
    echo "  got: $first"
    fail=1
  else
    echo "ok   $base"
  fi
done

if [ -d "$ROOT/tests/check" ]; then
  for f in "$ROOT"/tests/check/*.cute; do
    [ -e "$f" ] || continue
    base="$(basename "$f")"
    if "$CUTEC" compile "$f" --out-dir "$TMP/out" --bindings "$BINDINGS" >"$TMP/$base.out" 2>&1; then
      echo "ok   check/$base"
    else
      echo "FAIL check/$base"
      cat "$TMP/$base.out"
      fail=1
    fi
  done
fi

exit $fail
