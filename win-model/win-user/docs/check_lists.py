# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""check_lists.py: compares the lists that have to agree. It ends with 0 if they do.

- The functions of the model are those that a program can reach: `KNOWN_IMPORTS`, which the compiler lets a program declare, and
  the two lists of the runtime. Each has the DLL that they say.
- The table in Lean and the one in AnTT have the same rows and the same short names for parameters.

A function that the backend lists but the model does not cover is a problem, unless it is in NOT_COVERED. Each entry of
NOT_COVERED names the reason, and `docs/COVERAGE.md` says what the model leaves out. A function in NOT_COVERED that the
model does cover is a problem too: the list must match reality.
"""

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
BACKEND = HERE.parent.parent / "rattle/compiler/backend/windows/src"
KNOWN = HERE.parent.parent / "rattle/compiler/backend/abi/ffi/foreign/src/windows/known_imports.rt"
DLLS = {
    "kernel32.dll": "kernel32", "api-ms-win-core-synch-l1-2-0.dll": "synch", "ws2_32.dll": "ws2_32",
    "iphlpapi.dll": "iphlpapi", "bcryptprimitives.dll": "bcryptprimitives",
}  # fmt: skip

# Functions that the backend lists but the model does not cover, with the reason. The model cannot represent
# a callback that Windows runs in the process, a thread that Windows itself starts, thread-local storage, or a
# thread's exit code. See `docs/COVERAGE.md`.
NOT_COVERED = {
    "CopyFileExW": "copies a whole file inside the call and can call the program back; the model has no callback",
    "EnumSystemLocalesEx": "calls a program callback inside the call; the model has no callback",
    "GenerateConsoleCtrlEvent": "sends a console control event; the model does not cover console control",
    "GetExitCodeThread": "gives a thread's exit code; the model does not keep exit codes",
    "GetProcAddress": "gives a function of a library by its name; the model has no loader",
    "LoadLibraryExW": "loads a library, whose start code runs inside the call; the model has no loader",
    "SetConsoleCtrlHandler": "registers a program callback that Windows runs on a thread it starts; no callback, no such thread",
    "SetStdHandle": "changes what GetStdHandle gives; in the model that answer stays the same",
    "TlsAlloc": "thread-local storage; the model has no TLS",
    "TlsGetValue": "thread-local storage; the model has no TLS",
    "TlsSetValue": "thread-local storage; the model has no TLS",
    "WSADuplicateSocketW": "describes a socket for a second WSASocketW to open; the model does not tie the two calls",
}


def read(path):
    return path.read_text(encoding="utf-8")


def quoted(text, start):
    """The names between `= [` and `];` in the constant that starts here."""
    body = text[text.index(start) :]
    body = body[body.index("= [") : body.index("];")]
    return re.findall(r'"([^"]+)"', body)


def reachable():
    known = quoted(read(KNOWN), "pub const KNOWN_IMPORTS")
    found = {name: DLLS[dll] for dll, name in zip(known[::2], known[1::2])}
    routines = read(BACKEND / "routines.rt")
    for start, dll in (("pub const IMPORTS", "kernel32"), ("pub const SYNCH_IMPORTS", "synch")):
        for name in quoted(routines, start):
            if found.setdefault(name, dll) != dll:
                raise ValueError(f"{name} is in {found[name]} and in {dll}")
    return found


def words(text):
    """The names, numbers and brackets of an expression, without the types that AnTT writes before a name."""
    text = re.sub(r"--[^\n]*|/-.*?-/", " ", text, flags=re.S)
    found = re.findall(r"0x[0-9A-Fa-f]+|\d+|[A-Za-z_][\w.]*|\.\w+|[\[\]()]", text)
    return [str(int(w, 0)) if w[0].isdigit() else w.split(".")[-1] for w in found]


FIELDS = ("dll", "params", "returns", "effect", "behind")
DEFAULTS = {"effect": ["none"], "behind": ["nothing"]}


def fields(text, sign):
    parts = re.split(r"\b(" + "|".join(FIELDS) + r") " + sign + r"\s", text)
    return DEFAULTS | {name: words(body) for name, body in zip(parts[1::2], parts[2::2])}


def lean_tables():
    text = read(HERE / "lean/WinUser/Rows.lean")
    short, table = text.split("def row : Api → Row")
    table = table[: table.index("end WinUser")]
    table = re.sub(r"--[^\n]*|/-.*?-/", " ", table, flags=re.S)
    rows = {name: fields(body, ":=") for name, body in re.findall(r"\n  \| \.(\w+) =>(.*?)(?=\n  \| |\Z)", table, re.S)}
    short = re.sub(r"/-.*?-/", " ", short, flags=re.S)
    names = re.findall(r"^def (\w+)[^\n]*? :=(.*?)(?=^def |^end )", short, re.M | re.S)
    return rows, {name: words(body) for name, body in names}


def antt_tables():
    text = read(HERE / "antt/WinUser/Rows.antt")
    short, table = text.split("unfoldable pub row : Api → Row")
    rows = {name: fields(body, "=") for name, body in re.findall(r"^row Api\.(\w+) =(.*?)(?=^row |\Z)", table, re.M | re.S)}
    short = re.sub(r"--[^\n]*", " ", short)
    names = re.findall(r"^abbrev pub (\w+) :[^\n]*\n\1[^=\n]* =(.*?)(?=^abbrev |\Z)", short, re.M | re.S)
    return rows, {name: words(body) for name, body in names}


def differences(what, one, two, first, second):
    for name in sorted(one.keys() | two.keys()):
        if one.get(name) != two.get(name):
            yield f"{what} {name}: {first} has {one.get(name)}, {second} has {two.get(name)}"


def main():
    lean, lean_short = lean_tables()
    antt, antt_short = antt_tables()
    dlls = {name: row["dll"][0] for name, row in lean.items()}
    backend = reachable()
    problems = []
    # A backend function with no row in the model: either a known gap, or a problem.
    for name in sorted(backend.keys() - dlls.keys()):
        if name in NOT_COVERED:
            print(f"not covered: {name} ({backend[name]}): {NOT_COVERED[name]}")
        else:
            problems.append(f"function {name}: the backend has {backend[name]}, the model has None")
    # A row in the model for a function the backend does not list.
    for name in sorted(dlls.keys() - backend.keys()):
        problems.append(f"function {name}: the backend has None, the model has {dlls[name]}")
    # A function that both have, in another DLL.
    for name in sorted(dlls.keys() & backend.keys()):
        if dlls[name] != backend[name]:
            problems.append(f"function {name}: the backend has {backend[name]}, the model has {dlls[name]}")
    # A function listed as not covered that the model does cover: the list must match reality.
    for name in sorted(NOT_COVERED.keys() & dlls.keys()):
        problems.append(f"not-covered {name}: the model has a row, remove it from NOT_COVERED")
    problems.extend(differences("row", lean, antt, "Lean", "AnTT"))
    problems.extend(differences("short name", lean_short, antt_short, "Lean", "AnTT"))
    if not lean or not lean_short:
        problems.append("the tables were not found")
    for problem in problems:
        print(problem)
    if not problems:
        not_cov = len(NOT_COVERED.keys() & backend.keys() - dlls.keys())
        suffix = f", {not_cov} not covered" if not_cov else ""
        print(f"{len(lean)} functions and {len(lean_short)} short names agree{suffix}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
