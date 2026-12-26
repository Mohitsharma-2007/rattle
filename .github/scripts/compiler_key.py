#!/usr/bin/env python3
"""Name the sources of the Rattle compiler, as the key under which CI caches it.

The key is a hash of every file that rattle/bootstrap.sh can read, with its path,
as git has them in the commit that is checked out. A page of documentation, an
example and a test program are not among them, so a change to one keeps the key.
antt is: the compiler links it. What a build leaves behind never counts.

bootstrap.yml saves the compiler under this key, and every workflow that needs a
compiler asks for it. The key starts with PREFIX, so one that has no compiler of
its own sources gets the newest there is, and has to say so.

A compiler of a commit that is not on main, built to check that commit's proofs, is
kept under another name, the second line. No other workflow asks for that one, and
the prefix of the first never finds it: main's next compiler is built by main's last.

Usage: compiler_key.py [FOLDER]    prints key=KEY and trial=KEY, two lines for
GITHUB_OUTPUT. FOLDER is a checkout of the sources, by default this one.
"""
import hashlib
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PREFIX, TRIAL = "compiler-Linux-", "trial-compiler-"
FOLDERS = ("antt", "rattle", "x86-model")
# Folders that the bootstrap doesn't read if it is given a compiler. rattle/reference makes only a first compiler, and
# stages 4 and 5 are compiled from the compiler's own sources whoever compiled stage 1.
UNREAD = (
    "antt/bench", "antt/docs", "antt/editors", "antt/fixtures", "antt/mathlib",
    "rattle/docs", "rattle/examples", "rattle/reference", "rattle/tests",
    "x86-model/x86-demo", "x86-model/x86-examples",
)
PAGE = "README.md"


def counts(path):
    """True when a change to this file may give another compiler."""
    parts = path.split("/")
    return parts[0] in FOLDERS and parts[-1] != PAGE and "/".join(parts[:2]) not in UNREAD


def filters():
    """The same rule as the `paths` of a workflow."""
    return [*(f"{it}/**" for it in FOLDERS), *(f"!{it}/**" for it in UNREAD), f"!**/{PAGE}"]


def files(repo=ROOT, commit="HEAD"):
    """{path: (mode, id)} of the files that count."""
    out = subprocess.run(["git", "-C", str(repo), "ls-tree", "-r", "-z", commit, "--", *FOLDERS],
                         check=True, capture_output=True).stdout.decode()
    found = {}
    for line in filter(None, out.split("\0")):
        what, path = line.split("\t", 1)
        mode, _, name = what.split()
        if counts(path):
            found[path] = (mode, name)
    return found


def key(found):
    for folder in FOLDERS:
        if not any(path.startswith(f"{folder}/") for path in found):
            raise ValueError(f"this commit has no file of {folder}/, so the key would not name the compiler's sources")
    text = "".join(f"{mode} {name} {path}\0" for path, (mode, name) in sorted(found.items()))
    return PREFIX + hashlib.sha256(text.encode()).hexdigest()


if __name__ == "__main__":
    if len(sys.argv) > 2:
        sys.exit(__doc__.strip())
    KEY = key(files(*sys.argv[1:]))
    print(f"key={KEY}\ntrial={KEY.replace(PREFIX, TRIAL)}")
