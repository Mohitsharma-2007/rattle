#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Runs the browser tests of stack/ that it is given, then checks that they can fail.

    python3 -B .github/scripts/stack_browser.py ui-web/test.py app/test.py

The `stack library tests` job and tools/check.py run it with the tests that
stack_scope.py picks for a change. Each test compiles its app to WebAssembly
and opens it in headless Chrome or Chromium ($CHROME, or the one installed).
Every test runs, also after one failed, so one run names all that is broken.

A browser test that no longer clicks anything would pass for good. So when
PLANTED's test passed, it runs once more on a copy of stack/ whose example app
lost its click handler, and has to fail there for that reason.
"""
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The longest takes about a minute; a page that never answers must not hold the runner.
SECONDS = 300
# (test, the file with the bug, its text, the text with the bug, what the failing test says)
PLANTED = ("ui-web/test_lazy.py", "ui-web/examples/settings.rs",
           '            .attr("data-on-click", "toggle")\n            .unwrap()\n', "", "chunk did not update")


def run(stack, test, seconds=SECONDS):
    """(whether it passed, what it printed)"""
    try:
        done = subprocess.run([sys.executable, "-B", str(stack / test)], stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace", timeout=seconds)
    except subprocess.TimeoutExpired as late:
        said = late.stdout or b""
        return False, (said if isinstance(said, str) else said.decode("utf-8", "replace")) + f"no result in {seconds} seconds\n"
    return done.returncode == 0, done.stdout


def planted(stack, plant=PLANTED):
    """What is wrong when the test does not catch the planted bug; None when it does."""
    test, file, old, new, reason = plant
    with tempfile.TemporaryDirectory(prefix="stack-browser-") as tmp:
        copy = Path(tmp) / "stack"
        shutil.copytree(stack, copy, ignore=shutil.ignore_patterns("__pycache__", "target"))
        text = (copy / file).read_text(encoding="utf-8")
        if text.count(old) != 1:
            return f"the text of the planted bug occurs {text.count(old)} times in {file}, not once"
        (copy / file).write_text(text.replace(old, new), encoding="utf-8")
        passed, said = run(copy, test)
    if passed:
        return f"{test} passes although {file} lost its click handler"
    if reason not in said:
        return f"{test} fails on the planted bug, but does not say {reason!r}:\n{said}"
    return None


def main(tests, stack=ROOT / "stack", plant=PLANTED):
    if not tests:
        print("stack_browser.py: name at least one test, such as ui-web/test.py", file=sys.stderr)
        return 2
    bad = []
    for test in tests:
        start = time.monotonic()
        passed, said = run(stack, test)
        print(f"== {test}: {'passed' if passed else 'FAILED'} in {time.monotonic() - start:.0f} s\n{said}", flush=True)
        if not passed:
            bad.append(test)
    if plant[0] in tests and plant[0] not in bad:
        if wrong := planted(stack, plant):
            print(f"== planted bug: MISSED\n{wrong}", flush=True)
            bad.append("the planted bug")
        else:
            print(f"== planted bug: caught, {plant[0]} fails without the click handler", flush=True)
    print(f"stack_browser.py: {len(tests)} tests, failed: {', '.join(bad) or 'none'}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
