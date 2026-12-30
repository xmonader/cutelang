#!/usr/bin/env bash
# Checks docs/TUTORIAL.md and docs/GUIDE.md against the files in docs/samples.
#
# (a) Every sample is compiled and run, in one CMake build of docs/samples.
#   NAME.cute with NAME.out   the program runs in a scratch directory with the
#                             arguments of NAME.args (one line, optional). Its
#                             stdout must equal NAME.out, its exit code must be
#                             NAME.exitcode (default 0), and its stderr must
#                             contain every line of NAME.err (optional).
#   NAME_test.cute            the tests of the program NAME pass with CTest, and
#                             `ctest -N` lists exactly the names in NAME_test.out.
#   NAME.cute with NAME.err   only (no NAME.out): `cutec check` must fail, and
#                             its output must contain every line of NAME.err.
#
# (b) A code block in either document marked `sample=NAME`, `output=NAME` or
#     `error=NAME` must equal docs/samples/NAME.cute, NAME.out or NAME.err byte
#     for byte. Every program, output and message in docs/samples must be named by a block.
#
# CUTE_JOBS sets the number of parallel jobs (default 3). CUTE_QCORO_SOURCE, when
# set, is a QCoro source tree used instead of a download.
set -uo pipefail
ulimit -c 0

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SAMPLES="$ROOT/docs/samples"
BUILD="$ROOT/build/docs-samples"
RUN="$BUILD/run"
CUTEC="$ROOT/target/release/cutec"
BINDINGS="$ROOT/bindings/qt6"
JOBS="${CUTE_JOBS:-3}"
LOGS="$(mktemp -d)"
trap 'rm -rf "$LOGS"' EXIT
fail=0

[ -x "$CUTEC" ] || { echo "check_docs: $CUTEC is missing, run make build"; exit 1; }

flags=(-G Ninja -DCMAKE_PREFIX_PATH="$ROOT/cmake")
[ -n "${CUTE_QCORO_SOURCE:-}" ] && flags+=(-DFETCHCONTENT_SOURCE_DIR_QCORO="$CUTE_QCORO_SOURCE")
if ! cmake -S "$SAMPLES" -B "$BUILD" "${flags[@]}" >"$LOGS/configure.log" 2>&1 ||
  ! cmake --build "$BUILD" -j"$JOBS" >"$LOGS/build.log" 2>&1; then
  grep -E 'error|FAILED:' "$LOGS/configure.log" "$LOGS/build.log" | cut -c1-400 | head -60
  echo "check_docs: the samples do not build"
  exit 1
fi

# Every program with a .out, and the .err files that stand for a compile error.
programs=()
compile_errors=()
for src in "$SAMPLES"/*.cute; do
  name="$(basename "$src" .cute)"
  case "$name" in
    *_test) ;;
    *) if [ -f "$SAMPLES/$name.out" ]; then programs+=("$name")
       elif [ -f "$SAMPLES/$name.err" ]; then compile_errors+=("$name")
       else echo "FAIL $name.cute: needs $name.out or $name.err"; fail=1; fi ;;
  esac
done

# Every line of $2 must appear in $1.
lines_in() { # text-file expected-file
  local line
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    if ! grep -qF -- "$line" "$1"; then
      echo "  missing: $line"
      return 1
    fi
  done <"$2"
}

check_program() { # name
  local name="$1" dir="$RUN/$1" args=() want=0 rc
  rm -rf "$dir" && mkdir -p "$dir"
  if [ -f "$SAMPLES/$name.args" ]; then read -r -a args <"$SAMPLES/$name.args"; fi
  if [ -f "$SAMPLES/$name.exitcode" ]; then want="$(cat "$SAMPLES/$name.exitcode")"; fi
  # The shell's own "Aborted" notice is noise; the program's stderr is kept.
  (cd "$dir" && QT_QPA_PLATFORM=offscreen timeout 60 "$BUILD/sample_$name" "${args[@]}" \
    >"$LOGS/$name.stdout" 2>"$LOGS/$name.stderr") 2>/dev/null
  rc=$?
  if ! diff -u "$SAMPLES/$name.out" "$LOGS/$name.stdout" >"$LOGS/$name.diff"; then
    echo "FAIL $name: output differs from $name.out"; cat "$LOGS/$name.diff"; return 1
  fi
  if [ -f "$SAMPLES/$name.err" ] && ! lines_in "$LOGS/$name.stderr" "$SAMPLES/$name.err"; then
    echo "FAIL $name: stderr lacks the text of $name.err, stderr was:"; cat "$LOGS/$name.stderr"; return 1
  fi
  if [ "$rc" -ne "$want" ]; then
    echo "FAIL $name: exit code $rc, expected $want"; cat "$LOGS/$name.stderr"; return 1
  fi
  echo "ok   $name"
}

check_compile_error() { # name
  local name="$1" out rc
  out="$(cd "$SAMPLES" && "$CUTEC" check "$name.cute" --bindings "$BINDINGS" 2>&1)"
  rc=$?
  printf '%s\n' "$out" >"$LOGS/$name.check"
  if [ "$rc" -eq 0 ]; then
    echo "FAIL $name: compiles, but $name.err says it must not"; return 1
  fi
  if ! lines_in "$LOGS/$name.check" "$SAMPLES/$name.err"; then
    echo "FAIL $name: the compiler output lacks the text of $name.err, output was:"
    echo "$out"; return 1
  fi
  echo "ok   $name"
}

for name in "${programs[@]}"; do
  check_program "$name" || fail=1
done
for name in "${compile_errors[@]}"; do
  check_compile_error "$name" || fail=1
done

# The tests of the samples, all run once.
if ! ctest --test-dir "$BUILD" -j"$JOBS" --output-on-failure >"$LOGS/ctest.log" 2>&1; then
  tail -80 "$LOGS/ctest.log"
  echo "FAIL the sample tests"
  fail=1
else
  grep 'tests passed' "$LOGS/ctest.log"
fi
for src in "$SAMPLES"/*_test.cute; do
  [ -e "$src" ] || continue
  base="$(basename "$src" _test.cute)"
  ctest --test-dir "$BUILD" -N -R "^sample_$base\\." 2>/dev/null |
    sed -n 's/^ *Test *#[0-9]*: //p' >"$LOGS/$base.tests"
  if ! diff -u "$SAMPLES/${base}_test.out" "$LOGS/$base.tests"; then
    echo "FAIL ${base}_test: the test names differ from ${base}_test.out"; fail=1
  else
    echo "ok   ${base}_test ($(wc -l <"$LOGS/$base.tests") tests)"
  fi
done

# (b) The documents against the files.
python3 - "$ROOT" "$SAMPLES" <<'PY' || fail=1
import difflib, os, re, sys

root, samples = sys.argv[1], sys.argv[2]
docs = [os.path.join(root, "docs", "TUTORIAL.md"), os.path.join(root, "docs", "GUIDE.md")]
keys = {"sample": ".cute", "output": ".out", "error": ".err"}
failed = False
named = set()

for doc in docs:
    with open(doc, encoding="utf-8") as f:
        lines = f.read().split("\n")
    i = 0
    while i < len(lines):
        m = re.match(r"^(`{3,})(.*)$", lines[i])
        if not m:
            i += 1
            continue
        fence, info = m.group(1), m.group(2).strip()
        j = i + 1
        body = []
        while j < len(lines) and lines[j] != fence:
            body.append(lines[j])
            j += 1
        where = f"{os.path.relpath(doc, root)}:{i + 1}"
        i = j + 1
        marks = [t.split("=", 1) for t in info.split() if "=" in t]
        marks = [(k, v) for k, v in marks if k in keys]
        if not marks:
            continue
        if len(marks) > 1:
            print(f"FAIL {where}: a block names one sample file, found {len(marks)}")
            failed = True
            continue
        kind, name = marks[0]
        path = os.path.join(samples, name + keys[kind])
        named.add(os.path.basename(path))
        if not os.path.exists(path):
            print(f"FAIL {where}: no file {os.path.relpath(path, root)}")
            failed = True
            continue
        with open(path, encoding="utf-8") as f:
            want = f.read()
        got = "".join(line + "\n" for line in body)
        if got != want:
            print(f"FAIL {where}: the block differs from {os.path.relpath(path, root)}")
            sys.stdout.writelines(difflib.unified_diff(
                want.splitlines(True), got.splitlines(True),
                os.path.relpath(path, root), where))
            failed = True
        else:
            print(f"ok   {where} = {os.path.relpath(path, root)}")

for name in sorted(os.listdir(samples)):
    if name.endswith((".cute", ".out", ".err", ".args", ".exitcode")) and name not in named:
        if name.endswith((".args", ".exitcode", "_test.out")):
            continue
        print(f"FAIL {os.path.relpath(os.path.join(samples, name), root)}: no block in the documents shows it")
        failed = True

sys.exit(1 if failed else 0)
PY

[ "$fail" = 0 ] && echo "docs-test passed"
exit $fail
