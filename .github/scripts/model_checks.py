#!/usr/bin/env python3
"""Build the Lean models of the machines, and require a planted bug to fail each build.

    python3 -B .github/scripts/model_checks.py            # all three
    python3 -B .github/scripts/model_checks.py arm64-model

arm64-model, ptx-model and win-model say what an ARM64 processor, a GPU and
Windows do; the compiler's proofs for those targets rest on them. Their tests
are theorems and #guard lines that Lean checks as it builds. For each model
this runs, in a copy:

  1. the model's own commands, which must pass;
  2. one wrong rule planted in the model, after which "lake build" must fail in
     another file than the changed one: a test or a proof saw it, and it was
     not a slip of the plant itself.

It needs "lake" with the Lean version in each model's lean-toolchain
(models.yml installs it). It does not check the AnTT copies of the models, and
nothing on a GPU or on Windows.
"""
from __future__ import annotations

import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PY = [sys.executable, "-B"]

# name: (folder that lake builds, commands after the build, (file, text that is there once, replacement))
MODELS = {
    "arm64-model": (
        "arm64-model", [],
        # ADDS and SUBS no longer count the carry that comes in, so C is wrong when two numbers are equal.
        ("A64/Exec.lean", "c := a.toNat + b.toNat + cin ≥ 2 ^ 64", "c := a.toNat + b.toNat ≥ 2 ^ 64")),
    "ptx-model": (
        "ptx-model", [["lake", "exe", "ptx-cosim", "--self-test"], [*PY, "cosim/run_cosim.py", "--lean-only"]],
        ("PTXModel/Interp.lean", "(.f32 (left + right))", "(.f32 (left - right))")),
    "win-model": (
        "win-model/win-user/lean", [[*PY, "../trace/plant.py", ".lake/build/bin/win-trace", "../trace/recorded"]],
        # Windows could give a handle that is no multiple of 4.
        ("WinUser/State.lean", "value % 4 == 0 && value != 0", "value != 0")),
}

ERROR = re.compile(r"^error: (\S+?\.lean):\d+", re.M)


def seen_elsewhere(said, planted):
    """The whole normalized paths, relative to the model folder, of other files where lake reports an error."""
    planted = posixpath.normpath(planted)
    found = {posixpath.normpath(f) for f in ERROR.findall(said)}
    return sorted(f for f in found if f != planted)


def run(command, folder):
    done = subprocess.run(command, cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return done.returncode, done.stdout


def plant(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"the text to change is there {text.count(old)} times: {old}")
    return text.replace(old, new)


def check(name, run=run):
    """The problems of one model."""
    build, commands, (file, old, new) = MODELS[name]
    with tempfile.TemporaryDirectory() as temporary:
        shutil.copytree(ROOT / name, Path(temporary) / name, ignore=shutil.ignore_patterns(".lake"))
        folder = Path(temporary) / build
        for command in [["lake", "build"], *commands]:
            code, said = run(command, folder)
            if code:
                return [f"{name}: {' '.join(command)} ended with {code}:\n{said[-4000:]}"]
        path = folder / file
        path.write_text(plant(path.read_text(encoding="utf-8"), old, new), encoding="utf-8")
        code, said = run(["lake", "build"], folder)
        if not code:
            return [f"{name}: lake build still passes with a wrong rule in {file}: {new}"]
        where = seen_elsewhere(said, file)
        if not where:
            return [f"{name}: the build with a wrong rule in {file} failed, but no other file saw it:\n{said[-4000:]}"]
        print(f"{name}: passes, and the wrong rule in {file} fails {', '.join(where)}", flush=True)
    return []


def main(argv):
    names = argv or list(MODELS)
    unknown = [n for n in names if n not in MODELS]
    if unknown:
        print(f"no such model: {', '.join(unknown)} (there are {', '.join(MODELS)})")
        return 2
    found = [p for name in names for p in check(name)]
    print("\n".join(found), end="\n" if found else "")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
