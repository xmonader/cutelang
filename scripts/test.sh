#!/usr/bin/env bash
# Compiler tests that need no C++ build. Every `.cute` file is one independent
# check; they run in parallel, each printing its result in one write.
#   examples/fail, tests/fail  the first error must be on the `// error:` line
#                              and contain its text; each further marker needs
#                              an error on its line too. With a `// errors: N`
#                              line there must be no more than N in all
#   tests/check                must be accepted
#   tests/modules/<case>       `check --manifest main.manifest` there; the
#                              `// error:` line in one of its files, if any
# A file named `x_test.cute` is checked as a test file (`--test`).
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export CUTEC="$ROOT/target/release/cutec" BINDINGS="$ROOT/bindings/qt6"
cd "$ROOT" || exit 1

check_one() {
  local f="$1" out rc expected line first
  local args=("$f")
  # `x_test.cute` is checked as a file of tests.
  [[ "$f" == *_test.cute ]] && args=(--test "$f")
  out="$("$CUTEC" check "${args[@]}" --bindings "$BINDINGS" 2>&1)"
  rc=$?
  first="$(head -1 <<<"$out")"
  case "$f" in
    */fail/*)
      expected="$(sed -n 's/.*\/\/ error: //p' "$f" | head -1)"
      line="$(grep -n '// error: ' "$f" | head -1 | cut -d: -f1)"
      if [ -z "$expected" ]; then
        echo "FAIL $f: no '// error:' line"; return 1
      elif [ "$rc" -ne 1 ]; then
        echo "FAIL $f: exit code $rc, expected 1. $first"; return 1
      elif [[ "$first" != *"$f:$line:"* ]] || [[ "$first" != *"$expected"* ]]; then
        echo "FAIL $f: expected line $line containing: $expected"
        echo "  got: $first"
        return 1
      fi
      while IFS=: read -r line expected; do
        expected="${expected#*// error: }"
        if ! grep -F "$f:$line:" <<<"$out" | grep -qF -- "$expected"; then
          echo "FAIL $f: no error on line $line containing: $expected"; return 1
        fi
      done < <(grep -n '// error: ' "$f" | tail -n +2)
      expected="$(sed -n 's/^\/\/ errors: //p' "$f")"
      line="$(grep -c "^$f:[0-9]*:[0-9]*: error: " <<<"$out")"
      if [ -n "$expected" ] && [ "$line" -ne "$expected" ]; then
        echo "FAIL $f: $line errors, expected $expected"; echo "$out"; return 1
      fi ;;
    *)
      if [ "$rc" -ne 0 ]; then echo "FAIL $f"; echo "$out"; return 1; fi ;;
  esac
  echo "ok   $f"
}
export -f check_one

check_case() {
  local d="${1%/}" out rc at file line expected first
  out="$(cd "$d" && "$CUTEC" check --manifest main.manifest --bindings "$BINDINGS" 2>&1)"
  rc=$?
  first="$(head -1 <<<"$out")"
  at="$(cd "$d" && grep -Hn '// error: ' ./*.cute | head -1)"
  if [ -z "$at" ]; then
    if [ "$rc" -ne 0 ]; then echo "FAIL $d"; echo "$out"; return 1; fi
  else
    file="${at%%:*}" line="${at#*:}" expected="${at#*// error: }"
    file="${file#./}" line="${line%%:*}"
    if [ "$rc" -ne 1 ] || [[ "$first" != *"$file:$line:"* ]] || [[ "$first" != *"$expected"* ]]; then
      echo "FAIL $d: exit code $rc, expected 1 at $file:$line containing: $expected"
      echo "  got: $first"
      return 1
    fi
  fi
  echo "ok   $d"
}
export -f check_case

shopt -s nullglob
files=(examples/fail/*.cute tests/fail/*.cute tests/check/*.cute)
printf '%s\0' "${files[@]}" | xargs -0 -P "${CUTE_JOBS:-8}" -I{} bash -c 'r="$(check_one "$1")"; rc=$?; printf "%s\n" "$r"; exit $rc' _ {}
status=$?
printf '%s\0' tests/modules/*/ | xargs -0 -P "${CUTE_JOBS:-8}" -I{} bash -c 'r="$(check_case "$1")"; rc=$?; printf "%s\n" "$r"; exit $rc' _ {} || status=1
exit $status
