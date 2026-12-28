#!/usr/bin/env bash
# The runtime of `background`, plain and under ThreadSanitizer. Qt is not
# instrumented, so what its libraries do is ignored; the runtime hands every
# datum over through `std::mutex`, which the sanitizer sees. Two races made on
# purpose must be reported, or a clean run means nothing.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export QT_QPA_PLATFORM=offscreen
ulimit -c 0
JOBS="${CUTE_JOBS:-8}"
TSAN="ignore_noninstrumented_modules=1:halt_on_error=1"
LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT
fail=0

build() { # name flags
  local dir="$ROOT/build/background-$1"
  local flags="-Wall -Wextra -Werror $2"
  if ! cmake -G Ninja -S "$ROOT/tests/background" -B "$dir" -DCMAKE_PREFIX_PATH="$ROOT/cmake" -DCMAKE_CXX_FLAGS="$flags" \
    -DCMAKE_EXE_LINKER_FLAGS="$2" >"$LOG" 2>&1 || ! cmake --build "$dir" -j"$JOBS" >>"$LOG" 2>&1; then
    grep -E 'error|FAILED:' "$LOG" | head -40
    exit 1
  fi
}

expect() { # name wanted-status stderr-or-stdout-text command...
  local name="$1" want="$2" text="$3" rc
  shift 3
  timeout 120 "$@" >"$LOG" 2>&1
  rc=$?
  if [ "$rc" -ne "$want" ] || ! grep -qF -- "$text" "$LOG"; then
    echo "FAIL $name: exit code $rc, expected $want and \"$text\""
    head -60 "$LOG"
    fail=1
  else
    echo "ok   $name"
  fi
}

build plain ""
build tsan "-g1 -fsanitize=thread"

plain="$ROOT/build/background-plain"
expect "jobs" 0 "all job tests passed" "$plain/jobs"
expect "a job that does not stop" 7 "cute: a background job did not stop; ending the program" "$plain/stuck"
# The whole output, not one line of it.
prints() { # program directory-in-tests/run
  local out
  out="$("$1" 2>&1)" || return
  diff <(printf '%s\n' "$out") "$ROOT/tests/run/$2/expected.txt" && echo "as expected"
}
export -f prints
export ROOT
for p in jobs objects handles streams dispatch; do
  expect "a Cute program with $p" 0 "as expected" bash -c 'prints "$1" "$2"' _ "$plain/cute_$p" "background_$p"
done

tsan="$ROOT/build/background-tsan"
export TSAN_OPTIONS="$TSAN"
expect "canary: a plain variable" 66 "WARNING: ThreadSanitizer: data race" "$tsan/canary" plain
expect "canary: a shared buffer" 66 "WARNING: ThreadSanitizer: data race" "$tsan/canary" buffer
expect "jobs under ThreadSanitizer" 0 "all job tests passed" "$tsan/jobs"
expect "a job that does not stop, under ThreadSanitizer" 7 "did not stop" "$tsan/stuck"
for p in jobs objects handles streams dispatch; do
  expect "a Cute program with $p, under ThreadSanitizer" 0 "as expected" bash -c 'prints "$1" "$2"' _ "$tsan/cute_$p" "background_$p"
done
prints_library() { diff <("$1" 2>&1) "$ROOT/tests/background/library/expected.txt" && echo "as expected"; }
export -f prints_library
for p in "$plain" "$tsan"; do
  expect "a job of a used module, ${p##*-}" 0 "as expected" bash -c 'prints_library "$1"' _ "$p/cute_library"
  expect "the jobs of a test end with it, ${p##*-}" 0 "4 passed, 0 failed" env TSAN_OPTIONS="$TSAN:report_thread_leaks=0" "$p/background_jobs.jobs_test"
  expect "async main keeps its exit code, ${p##*-}" 3 "did not stop" "$p/exit_async"
  expect "plain main keeps its exit code, ${p##*-}" 5 "did not stop" "$p/exit_plain"
done
rm -rf "$tsan"
exit $fail
