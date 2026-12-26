# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Build programs on the libraries of stack/: the one place where a script of the stack gets a compiler.

A script that needs an example or a tool of its own calls build() here, and neither names a compiler nor lists
the crates below the ones it uses: test.sh (rustc) and rattle.sh (Rattle) build the libraries and the programs,
as STACK_PROGRAMS in reach.sh says. STACK_COMPILER chooses between them: unset or `rustc` is rustc, and anything
else is the folder that holds Rattle (rattle and std/, as rattle.sh takes it).
"""

from pathlib import Path
import os
import subprocess
import sys

STACK = Path(__file__).resolve().parent


def lines(programs):
    """STACK_PROGRAMS for {name: source} or {name: (source, option, ...)}."""
    rows = []
    for name, wanted in programs.items():
        source, *options = wanted if isinstance(wanted, (tuple, list)) else (wanted,)
        row = [name, str(Path(source).resolve()), *options]
        if any(not part or "\t" in part or "\n" in part for part in row):
            raise ValueError(f"{name}: no part of a program's line may be empty or hold a tab or a line end")
        rows.append("\t".join(row))
    return "\n".join(rows)


def command(compiler, crates):
    """The script that builds with `compiler`, and its arguments."""
    if compiler in ("", "rustc"):
        if sys.platform == "win32":
            raise SystemExit("stack/programs.py: test.ps1 does not build STACK_PROGRAMS yet, so not on Windows")
        return [str(STACK / "test.sh"), *crates]
    return [str(STACK / "rattle.sh"), compiler, *crates]


def build(out, crates, programs, *, flags="", compiler=None):
    """Build the libraries of `crates` (folders of stack/) and what they use into `out`, and each of `programs` on
    them. It gives {name: the program's file}. `flags` are rustc's for every library and program of the run, so
    only rustc takes them; `compiler` is STACK_COMPILER unless it is given."""
    compiler = os.environ.get("STACK_COMPILER", "") if compiler is None else compiler
    asked = command(compiler, crates)
    if flags and asked[0].endswith("rattle.sh"):
        raise SystemExit(f"stack/programs.py: Rattle takes no flags of rustc ({flags})")
    env = {**os.environ, "STACK_OUT": str(out), "STACK_BUILD_ONLY": "1", "STACK_PROGRAMS": lines(programs)}
    if flags:
        env["STACK_RUSTFLAGS"] = flags
    subprocess.run(asked, check=True, env=env, stdout=subprocess.DEVNULL)
    return {name: Path(out) / "asked" / name for name in programs}
