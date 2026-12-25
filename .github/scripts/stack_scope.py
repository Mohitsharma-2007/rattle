#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Which stack/ crates a pull request's negative controls cover, on how many runners, and which browser tests run.

stack/controls.py holds thousands of controls, and every pull request touching
stack/ ran all of them however small the change (22 Dec 2026). A control plants a bug in one crate and
needs that crate's tests to catch it, so a change can only break the controls
of the crates it changes and of the crates built on them (test.sh's CRATES
lists each crate's dependencies).

So a pull request runs the controls of the changed crates and every crate that
depends on them, on one runner for every PER_PART of them (at least one).
Nearly every such change also adds its own controls to controls.py. When that
file or test.sh differs from BASE only in its rows, the crates of those rows
join in (controls.py: that crate; test.sh: that crate and its dependents). Any
other change to a shared file in stack/ runs everything. A push to main is
judged the same way, by what main changed since its last green run; after a red
run, and in the whole run that main-whole.yml asks for once a day, every control
runs (--all). cargo-rattle/ and stack/README.md are read by no control.

The browser tests (stack_browser.py) follow the same rule: one runs when the
change reaches its own crate or a crate that it builds. They are found by what
they say, not listed, so a new one cannot be forgotten.

    git diff --name-only --no-renames BASE HEAD | stack_scope.py [--all] [--base BASE]
prints four lines for $GITHUB_OUTPUT:
    stack_crates=NAMES     space separated; empty means every crate
    stack_controls=true    false when no control is in scope (the tests still run)
    stack_parts=[1,2,...]  the matrix
    stack_browser=TESTS    space separated, below stack/; empty means none
"""
import ast
import importlib.util
import math
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# A part of 300 controls takes about 3 minutes, inside the job's timeout (#748).
PER_PART = 300
# Files outside stack/ that decide how the controls run: changing one runs them all.
RUNS_ALL = {".github/workflows/antt.yml", ".github/scripts/stack_scope.py", ".github/scripts/stack_browser.py"}
# In stack/, but no crate builds or reads them, so no control can notice them.
NO_CONTROL = ("stack/cargo-rattle/", "stack/README.md")
# What a test says when it opens Chrome: with stack/chrome.py, or with a finder of its own.
OPENS_BROWSER = re.compile(r"^from chrome import|^import chrome\b|\bbrowser\(\)", re.M)
# Folders with a browser test and no crate.
NO_CRATE = {"playground"}
CRATES_BLOCK = re.compile(r"^CRATES=\(\n(.*?)^\)", re.M | re.S)


def crates(test_sh):
    """{folder: {folders it depends on}} from test.sh's CRATES."""
    block = CRATES_BLOCK.search(test_sh)[1]
    rows = re.findall(r'^\s*"([\w-]+):(\w+):([\w,]*)"', block, re.M)
    folder_of = {name: folder for folder, name, _ in rows}
    return {folder: {folder_of[d] for d in deps.split(",") if d} for folder, _, deps in rows}


def counts(controls):
    """{crate folder: number of controls} from controls.py's CONTROLS rows."""
    out = {}
    for control in controls:
        out[control[0]] = out.get(control[0], 0) + 1
    return out


def load_controls(path):
    """controls.py's own CONTROLS list: its rows come in several spellings, so
    reading the module beats matching its text."""
    spec = importlib.util.spec_from_file_location("stack_controls", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.CONTROLS


def without_controls(source):
    """controls.py's code with its list of controls taken out."""
    tree = ast.parse(source)
    lists = [n for n in tree.body if isinstance(n, ast.Assign)
             and [getattr(t, "id", None) for t in n.targets] == ["CONTROLS"]]
    if len(lists) != 1:
        raise ValueError("controls.py assigns CONTROLS %d times" % len(lists))
    lists[0].value = ast.Constant(None)
    return ast.dump(tree)


def rows_of(source):
    """The controls that this text of controls.py lists, each as (crate folder, its whole row)."""
    with tempfile.TemporaryDirectory(prefix="stack-scope-") as tmp:
        path = Path(tmp) / "controls.py"
        path.write_text(source, encoding="utf-8")
        return {(control[0], repr(control)) for control in load_controls(path)}


def changed_controls(old, new):
    """The crates whose controls differ between two texts of controls.py; None when anything else in it does."""
    if without_controls(old) != without_controls(new):
        return None
    return {folder for folder, _ in rows_of(old) ^ rows_of(new)}


def changed_crates(old, new):
    """The crates whose rows differ between two texts of test.sh; None when anything else in it does."""
    if CRATES_BLOCK.sub("", old, count=1) != CRATES_BLOCK.sub("", new, count=1):
        return None
    lines = [{line.strip() for line in CRATES_BLOCK.search(text)[1].splitlines()} for text in (old, new)]
    differ = lines[0] ^ lines[1]
    rows = [re.fullmatch(r'"([\w-]+):\w+:[\w,]*"', line) for line in differ if line and not line.startswith("#")]
    return {row[1] for row in rows} if all(rows) else None


def compare(base, files):
    """What the shared files changed since the commit `base`: {file: crates, or None for everything}."""
    out = {}
    for name, differ in (("stack/controls.py", changed_controls), ("stack/test.sh", changed_crates)):
        if name not in files:
            continue
        try:
            old = subprocess.run(["git", "show", f"{base}:{name}"], cwd=ROOT, capture_output=True, check=True).stdout
            out[name] = differ(old.decode("utf-8"), (ROOT / name).read_text(encoding="utf-8"))
        except Exception as e:  # a text that cannot be read or compared: run everything
            print(f"stack_scope.py: {name} cannot be compared with {base}: {e}", file=sys.stderr)
            out[name] = None
    return out


def scope(files, graph, shared=None):
    """The folders whose controls a change can break, or None for every crate.
    `shared` is what compare() found; without it a shared file runs everything."""
    shared = shared or {}
    changed, own = set(), set()
    for f in files:
        if f in RUNS_ALL:
            return None
        if not f.startswith("stack/") or f.startswith(NO_CONTROL):
            continue
        if shared.get(f) is not None:
            # A control runs in its own crate alone; a crate's row also decides what is built on it.
            (own if f == "stack/controls.py" else changed).update(shared[f])
            continue
        parts = f.split("/")
        if len(parts) < 3 or parts[1] not in graph and parts[1] not in NO_CRATE:
            return None  # a shared file
        changed.add(parts[1])
    reach = set(changed)
    grew = True
    while grew:
        grew = False
        for folder, deps in graph.items():
            if folder not in reach and deps & reach:
                reach.add(folder)
                grew = True
    return reach | own


def parts(controls, per_part=PER_PART):
    """The matrix for this many controls: one part for every PER_PART, at least one."""
    return list(range(1, max(1, math.ceil(controls / per_part)) + 1))


def plan(files, graph, per_crate, everything=False, per_part=PER_PART, shared=None):
    """(crate names for controls.py, whether controls run, the parts matrix)."""
    reach = None if everything else scope(files, graph, shared)
    if reach is None:
        return [], True, parts(sum(per_crate.values()), per_part)
    wanted = sorted(f for f in reach if per_crate.get(f))
    if not wanted:
        return [], False, [1]
    return wanted, True, parts(sum(per_crate[f] for f in wanted), per_part)


def browser_tests(stack, graph):
    """{test, below stack/: the crates it runs}: its own, and each crate that a script beside it names."""
    out = {}
    for path in sorted(stack.rglob("test*.py")):
        if not OPENS_BROWSER.search(path.read_text(encoding="utf-8")):
            continue
        name = path.relative_to(stack).as_posix()
        beside = "\n".join(f.read_text(encoding="utf-8") for f in path.parent.glob("*.py"))
        out[name] = {name.split("/")[0]} | {word for word in re.findall(r"[\"']([\w-]+)[\"']", beside) if word in graph}
    return out


def browser_plan(files, graph, tests, everything=False, shared=None):
    """The browser tests that a change can break. No test reads controls.py."""
    reach = None if everything else scope([f for f in files if f != "stack/controls.py"], graph, shared)
    return [name for name, uses in tests.items() if reach is None or uses & reach]


def main(argv):
    graph = crates((ROOT / "stack/test.sh").read_text(encoding="utf-8"))
    per_crate = counts(load_controls(ROOT / "stack/controls.py"))
    files = sys.stdin.read().split()
    shared = compare(argv[argv.index("--base") + 1], files) if "--base" in argv else None
    everything = "--all" in argv[1:]
    names, run, parts = plan(files, graph, per_crate, everything, shared=shared)
    browser = browser_plan(files, graph, browser_tests(ROOT / "stack", graph), everything, shared)
    print(f"stack_crates={' '.join(names)}")
    print(f"stack_controls={'true' if run else 'false'}")
    print(f"stack_parts=[{','.join(map(str, parts))}]")
    print(f"stack_browser={' '.join(browser)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
