#!/usr/bin/env python3
"""Compare the models of the processors with the processor this runs on, one instruction at a time.

    python3 -B .github/scripts/model_hardware.py x86      # on x86-64 Linux with AVX2, FMA and BMI2
    python3 -B .github/scripts/model_hardware.py arm64    # on ARM64 Linux

A C program runs each instruction from many states and writes down the states after it. A Lean program
then runs the model from the same states. For each of the two this checks:

  1. the comparison finds no difference, and every instruction it should have was there;
  2. after one wrong rule is planted in the model, the comparison of the same recording finds it, in
     the instructions that have the rule.

The changed file is put back. It needs cc and lake, and leaves its recording in the folder --work, if
that is given. x86-model/x86-compare and arm64-model/test/hardware say what is not compared.
"""
from __future__ import annotations

import argparse
import platform
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CC = ["cc", "-O2", "-Wall", "-Wextra", "-Werror"]


def x86(work, inputs):
    here = ROOT / "x86-model/x86-compare"
    forms = ROOT / "rattle/compiler/backend/x86/tests/forms/src/forms.tsv"
    run([*CC, "-o", work / "record", here / "record.c"])
    run([work / "record", forms, str(inputs or 32), work / "records"])
    return here, "x86-compare", [forms, work / "records"]


def arm64(work, inputs):
    here = ROOT / "arm64-model"
    with open(work / "inputs", "w", encoding="utf-8") as out:
        run([sys.executable, "-B", here / "test/hardware/inputs.py", str(inputs or 2000)], stdout=out)
    run([*CC, "-fno-stack-protector", "-o", work / "record", here / "test/hardware/record.c"])
    run([work / "record", work / "inputs", work / "records"])
    return here, "a64-compare", [work / "records"]


# name: (machine, how to record, (file, text that is there once, replacement), where it must be seen)
MODELS = {
    "x86": (
        ("x86_64", "AMD64"), x86,
        # A shift whose count comes out as zero sets the flags.
        ("x86-model/x86/lean/X86/Insn/General/Shift.lean",
         "  when (k != 0) (flags a (f a))\n", "  flags a (f a)\n"), re.compile(r"^DIFFERS  \S+ Shift", re.M)),
    "arm64": (
        ("aarch64", "arm64"), arm64,
        # ADDS and SUBS no longer count the carry that comes in, so C is wrong when two numbers are equal.
        ("arm64-model/A64/Exec.lean",
         "c := a.toNat + b.toNat + cin ≥ 2 ^ 64", "c := a.toNat + b.toNat ≥ 2 ^ 64"),
        re.compile(r"^DIFFERS  subsReg ", re.M)),
}


def run(command, **more):
    print("+", *command, flush=True)
    subprocess.run([str(part) for part in command], check=True, **more)


def compare(folder, program, arguments):
    """The code and the text of the comparison, by a program built from the model as it is now."""
    run(["lake", "build", program], cwd=folder)
    done = subprocess.run([str(folder / ".lake/build/bin" / program), *map(str, arguments)],
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return done.returncode, done.stdout


def plant(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"the text to change is there {text.count(old)} times: {old}")
    return text.replace(old, new)


def judge(name, clean, planted, seen):
    """The problems of one model, from (code, text) of the two comparisons."""
    code, said = clean
    if code:
        return [f"{name}: the model differs from this processor, or a comparison is missing"]
    code, said = planted
    if code != 1 or not seen.search(said):
        return [f"{name}: the comparison did not find the wrong rule (it ended with {code}):\n{said[-4000:]}"]
    return []


def check(name, work, inputs):
    _, record, (file, old, new), seen = MODELS[name]
    what = record(work, inputs)
    clean = compare(*what)
    print(clean[1], flush=True)
    if clean[0]:
        return judge(name, clean, clean, seen)
    path = ROOT / file
    before = path.read_text(encoding="utf-8")
    path.write_text(plant(before, old, new), encoding="utf-8")
    try:
        planted = compare(*what)
    finally:
        path.write_text(before, encoding="utf-8")
    found = judge(name, clean, planted, seen)
    if not found:
        print(f"{name}: the wrong rule in {file} is found in {planted[1].count('DIFFERS')} places")
    return found


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("model", choices=MODELS)
    parser.add_argument("--inputs", type=int, default=0, help="states for each instruction")
    parser.add_argument("--work", type=Path, help="where the recording goes")
    asked = parser.parse_args(argv)
    if platform.system() != "Linux" or platform.machine() not in MODELS[asked.model][0]:
        print(f"{asked.model} is compared on Linux on that processor; this is {platform.system()} on {platform.machine()}")
        return 2
    with tempfile.TemporaryDirectory() as temporary:
        work = (asked.work or Path(temporary)).resolve()
        work.mkdir(parents=True, exist_ok=True)
        found = check(asked.model, work, asked.inputs)
    print("\n".join(found), end="\n" if found else "")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
