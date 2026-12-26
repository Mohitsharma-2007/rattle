#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Check AnTT's standard library twice with a built `antt`: once, and again from the cache.

The second run must say that it loaded every module of std from the cache, so
a cache that quietly checks everything again fails here. One recipe for each
workflow that builds a release binary (antt.yml, macos-build.yml, platforms.yml)
and for tools/check.py.

    antt_std_check.py ANTT_BINARY
"""
import re
import subprocess
import sys
from pathlib import Path

ANTT = Path(__file__).resolve().parents[2] / "antt"
LOADED = re.compile(r"library `std`: (\d+) module\(s\) \((\d+) unchanged, loaded from the cache")


def problem(second):
    """What is wrong with the output of the second run, or None."""
    if "cannot tell which build it is" in second:
        return "antt cannot tell which build it is, so it cannot use its cache"
    m = LOADED.search(second)
    if m is None or m[1] != m[2]:
        return "the second check did not load every module of std from the cache"
    return None


def main(argv):
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    said = ""
    for _ in range(2):
        run = subprocess.run([str(Path(argv[0]).resolve()), "check", "lib"], cwd=ANTT, encoding="utf-8", errors="replace",
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        said = run.stdout
        print(said, end="", flush=True)
        if run.returncode != 0:
            return 1
    bad = problem(said)
    if bad:
        print(f"::error::{bad}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
