#!/usr/bin/env python3
"""Compare the compilers that two bootstraps of one commit made.

It prints their SHA-256 sums, also in the job's summary. If the files differ, it
says how many bytes do and where the first one is, and fails.

Usage: same_bytes.py FILE FILE
"""
import hashlib
import os
import sys
from pathlib import Path


def compare(first, second):
    """What differs between two byte strings, or None."""
    if not first or not second:
        return "a file is empty"
    if first == second:
        return None
    if len(first) != len(second):
        return f"one has {len(first)} bytes and the other {len(second)}"
    places = [at for at, (a, b) in enumerate(zip(first, second)) if a != b]
    return f"{len(places)} of {len(first)} bytes differ, the first at {places[0]:#x}"


def main(argv):
    if len(argv) != 2:
        sys.exit(__doc__.strip().splitlines()[-1])
    if os.path.samefile(*argv):
        sys.exit("that is one file, not two")
    files = [Path(it).read_bytes() for it in argv]
    lines = [f"{hashlib.sha256(data).hexdigest()}  {name}" for name, data in zip(argv, files)]
    problem = compare(*files)
    text = "\n".join([*lines, f"They differ: {problem}." if problem else "Both bootstraps gave the same bytes."])
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
            out.write(f"```text\n{text}\n```\n")
    if problem:
        print(f"::error title=Two bootstraps of one commit differ::{problem}")
    return 1 if problem else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
