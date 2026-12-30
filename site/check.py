#!/usr/bin/env python3
"""Check the Cute code on the site against the compiler.

Every ```cute fence of site/content must be accepted by `cutec check`. A
```cute error fence must be refused with exactly the message of the ```text
fence below it. With --run, each program followed by an ```output fence is run
with the given runner and its output is compared.

    python3 site/check.py --cutec target/release/cutec
    python3 site/check.py --cutec CUTEC --run --runner 'CMD {file}'

The runner is a shell command; `{file}` is replaced by the path of the program.
It must print what the program prints and nothing else.
"""

import argparse
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from build import CONTENT, split_fences

TEST_BLOCK = re.compile(r'^(?:@\w+(?:\([^)\n]*\))?\s+)?(?:async\s+)?(?:test\s+"|(?:setup|cleanup)\s*\{)', re.M)
LOCATION = re.compile(r"^[^\s:]+\.cute(?=:\d+:\d+)", re.M)


def normalise(text):
    """Messages name the file they came from; the name is not part of the claim."""
    lines = [line.rstrip() for line in LOCATION.sub("main.cute", text).strip().splitlines()]
    return "\n".join(lines)


class Checker:
    def __init__(self, cutec, runner, workdir):
        self.cutec = str(cutec)
        self.runner = runner
        self.work = workdir
        self.failures = []
        self.counts = {"programs": 0, "tests": 0, "errors": 0, "parts": 0, "runs": 0}

    def fail(self, where, what):
        self.failures.append(f"{where}: {what}")

    def cutec_check(self, args):
        done = subprocess.run([self.cutec, "check", *args], cwd=self.work, capture_output=True, text=True, timeout=120)
        return done.returncode, (done.stdout + done.stderr)

    def write(self, name, text):
        (self.work / name).write_text(text)
        return name

    def check_program(self, where, code, previous):
        """Accept `code` alone, or as a test file, or as the test file of the program before it."""
        main = self.write("main.cute", code)
        if not TEST_BLOCK.search(code):
            status, message = self.cutec_check([main])
            self.counts["programs"] += 1
            if status:
                self.fail(where, "cutec refuses the program:\n" + message)
            return
        test = self.write("main_test.cute", code)
        attempts = [["--test", test]]
        if previous is not None:
            attempts.append([self.write("program.cute", previous), "--test", test])
        for args in attempts:
            status, message = self.cutec_check(args)
            if not status:
                self.counts["tests"] += 1
                return
        self.fail(where, "cutec refuses the test file:\n" + message)

    def check_error(self, where, code, expected):
        self.counts["errors"] += 1
        if expected is None:
            self.fail(where, "no ```text fence with the message follows the ```cute error fence")
            return
        status, message = self.cutec_check([self.write("main.cute", code)])
        if TEST_BLOCK.search(code) and normalise(message) != normalise(expected):
            status, message = self.cutec_check(["--test", self.write("main_test.cute", code)])
        if not status:
            self.fail(where, "cutec accepts a program that the page says is refused")
        elif normalise(message) != normalise(expected):
            self.fail(where, f"the message differs.\n--- page\n{normalise(expected)}\n--- cutec\n{normalise(message)}")

    def run(self, where, code, expected):
        self.counts["runs"] += 1
        folder = Path(tempfile.mkdtemp(dir=self.work))
        program = folder / "main.cute"
        program.write_text(code)
        command = self.runner.replace("{file}", shlex.quote(str(program)))
        try:
            done = subprocess.run(command, shell=True, cwd=folder, capture_output=True, text=True, timeout=600)
        except subprocess.TimeoutExpired:
            self.fail(where, "the runner did not finish")
            return
        finally:
            shutil.rmtree(folder, ignore_errors=True)
        got = [line.rstrip() for line in done.stdout.rstrip().splitlines()]
        want = [line.rstrip() for line in expected.rstrip().splitlines()]
        if got != want:
            self.fail(where, "the output differs.\n--- page\n%s\n--- run\n%s" % ("\n".join(want), done.stdout + done.stderr))

    def check_file(self, path):
        _, fences = split_fences(path.read_text(), path)
        previous = None
        for i, fence in enumerate(fences):
            where = f"{path.relative_to(CONTENT.parent.parent)}:{fence.line}"
            follower = fences[i + 1] if i + 1 < len(fences) else None
            if fence.info == "cute part":
                self.counts["parts"] += 1
            elif fence.info == "cute error":
                message = follower.body if follower and follower.info == "text" else None
                self.check_error(where, fence.body, message)
            elif fence.info == "cute":
                self.check_program(where, fence.body, previous)
                if follower and follower.info == "output" and self.runner:
                    self.run(where, fence.body, follower.body)
                if not TEST_BLOCK.search(fence.body):
                    previous = fence.body


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cutec", default=str(CONTENT.parent.parent / "target/release/cutec"))
    parser.add_argument("--run", action="store_true", help="also run the programs that have an ```output fence")
    parser.add_argument("--runner", help="shell command that builds and runs {file}")
    parser.add_argument("files", nargs="*", type=Path, help="content files; default: all")
    args = parser.parse_args()
    if args.run and not args.runner:
        parser.error("--run needs --runner")
    cutec = Path(args.cutec).resolve()
    if not cutec.is_file():
        parser.error(f"no compiler at {cutec}; run `make build` or pass --cutec")
    files = [f.resolve() for f in args.files] or sorted(CONTENT.rglob("*.md"))
    with tempfile.TemporaryDirectory(prefix="cute-site-") as work:
        checker = Checker(cutec, args.runner if args.run else None, Path(work))
        for path in files:
            checker.check_file(path)
    for failure in checker.failures:
        print(failure, file=sys.stderr)
    c = checker.counts
    print(
        f"{len(files)} pages: {c['programs']} programs and {c['tests']} test files checked, "
        f"{c['errors']} refused programs compared, {c['parts']} parts skipped, {c['runs']} runs, "
        f"{len(checker.failures)} failures"
    )
    return 1 if checker.failures else 0


if __name__ == "__main__":
    sys.exit(main())
