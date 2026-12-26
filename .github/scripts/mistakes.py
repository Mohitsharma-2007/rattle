#!/usr/bin/env python3
"""Keep MISTAKES.yaml honest: every lesson has a guard that exists.

MISTAKES.yaml has two maps keyed by the same lesson key:

  enforcement: key -> list of refs to the checks that fail if the mistake returns
  lessons:     key -> {cause, prevention, guards}

A ref is one of
  gate:PATH        a script or hook that exists in the tree
  lint:PATH        same
  workflow:PATH::NAME  a workflow file that exists and has a step or a job named NAME
  test:PATH::NAME  a test file that exists and contains NAME
  RT-..., OPT-...  a Redtest or Optimize id, kept as written

Checks (exit 1 on any problem):
  * both maps hold the same keys, and every lesson has cause and prevention;
  * every enforcement ref resolves in the tree;
  * every lesson key named by a `Mistake: KEY` commit trailer in REV_RANGE
    has a lesson. With --add-stubs a missing key gets a stub lesson written
    into MISTAKES.yaml; the stub reads TODO, which itself fails the check
    until someone fills it in, so a cited mistake is never forgotten.

  * no key is written twice in a map, and the keys of each map are in
    alphabetical order;
  * every value is one that any YAML reader accepts: text that holds ": " or
    " #", or that starts with a sign YAML gives a meaning, is in quotes.

Why the order: when every new lesson went to the end of its map, every two
open pull requests that each added one conflicted in the same lines. In
alphabetical order two new lessons land in different places and merge.
--sort rewrites the file in order. --resolve is for a merge that did
conflict in MISTAKES.yaml: it reads the three versions git keeps while the
conflict is open, keeps every lesson of both sides, and stops only when both
sides changed the same lesson in different ways.

Outside contributors never need a trailer: commits without one are fine.

Usage:
  python3 -B .github/scripts/mistakes.py [--commits REV_RANGE] [--add-stubs]
  python3 -B .github/scripts/mistakes.py --sort
  python3 -B .github/scripts/mistakes.py --resolve
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

TODO = "TODO"
TRAILER = re.compile(r"^Mistake:\s*([a-z0-9][a-z0-9-]*)\s*$", re.M)
KEY = re.compile(r"^  ([a-z0-9][a-z0-9-]*):\s*$")
FIELD = re.compile(r"^    ([a-z_]+):\s*(.*)$")
ITEM = re.compile(r"^  - (.+)$")
STEP = re.compile(r"^(?: {4}| {6}- | {8})name: (.+)$", re.M)  # of a job, of a step


SINGLE = re.compile(r"'(?:[^']|'')*'")
DOUBLE = re.compile(r'"(?:[^"\\]|\\.)*"')


def unquote(value: str) -> str:
    """The text of a YAML value written on one line."""
    if SINGLE.fullmatch(value):
        return value[1:-1].replace("''", "'")
    if DOUBLE.fullmatch(value):
        return re.sub(r"\\(.)", r"\1", value[1:-1])
    return value


def value_problem(value: str) -> str | None:
    """Why a YAML reader would refuse or misread this one-line value."""
    if SINGLE.fullmatch(value) or DOUBLE.fullmatch(value):
        return None
    if value[:1] in ("'", '"'):
        return "its quotes do not close at its end"
    if value[:1] == "[" and value[-1:] == "]":
        value = value[1:-1].strip()
    if value[:1] and value[0] in "&*!|>%@`{}[],#" or re.match(r"[-?:](\s|$)", value):
        return f"it starts with {value[0]}"
    if re.search(r":(\s|$)", value):
        return "it holds a colon followed by a space"
    if re.search(r"\s#", value):
        return "it holds a # after a space"
    return None


def yaml_problems(text: str) -> list[str]:
    """Each line of the two maps that is not plain YAML. This file was once
    read only by the reader below, so nobody saw that others refused it."""
    out: list[str] = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.startswith(" "):
            continue
        m = FIELD.match(line) or ITEM.match(line)
        why = value_problem(m.group(m.lastindex).strip()) if m else None
        if why:
            out.append(f"line {n}: not valid YAML, {why}; put the value in single quotes "
                       "and double each single quote inside it")
    return out


def parse(text: str) -> tuple[dict[str, list[str]], dict[str, dict[str, str]]]:
    """Read the two maps. The file is plain block YAML written by hand and by
    this script; a tiny reader keeps the check free of third-party modules."""
    enforcement: dict[str, list[str]] = {}
    lessons: dict[str, dict[str, str]] = {}
    section = None
    key = None
    for line in text.splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line.startswith(" "):
            section = line.split(":", 1)[0]
            key = None
            continue
        m = KEY.match(line)
        if m:
            key = m.group(1)
            if section == "enforcement":
                enforcement[key] = []
            elif section == "lessons":
                lessons[key] = {}
            continue
        if key is None:
            continue
        if section == "enforcement":
            m = ITEM.match(line)
            if m:
                enforcement[key].append(unquote(m.group(1).strip()))
        elif section == "lessons":
            m = FIELD.match(line)
            if m:
                lessons[key][m.group(1)] = unquote(m.group(2).strip())
    return enforcement, lessons


SECTIONS = ("enforcement", "lessons")


def split(text: str) -> tuple[list[str], dict[str, dict[str, str]], dict[str, list[str]], list[str]]:
    """Cut the file into (head, {section: {key: block}}, {section: comments}, twice).

    head is every line before the first map. A block is a key's lines, kept
    byte for byte. A comment inside a map is kept with that map and written
    above it. twice lists keys written more than once in one map."""
    head: list[str] = []
    blocks: dict[str, dict[str, str]] = {s: {} for s in SECTIONS}
    comments: dict[str, list[str]] = {s: [] for s in SECTIONS}
    twice: list[str] = []
    section = None
    key = None
    for line in text.splitlines(keepends=True):
        if not line.endswith("\n"):
            line += "\n"
        if not line.strip():
            continue
        top = line.split(":", 1)[0]
        if not line.startswith((" ", "#")) and top in SECTIONS:
            section, key = top, None
            continue
        if section is None:
            head.append(line)
            continue
        if line.startswith("#"):
            # A comment between the maps describes the map that follows it.
            comments["lessons" if section == "enforcement" else section].append(line)
            continue
        m = KEY.match(line)
        if m:
            key = m.group(1)
            if key in blocks[section]:
                twice.append(f"{key}: written twice in {section}")
            blocks[section][key] = line
        elif key is not None:
            blocks[section][key] += line
        else:
            raise ValueError(f"MISTAKES.yaml: a line in {section} before its first key: {line.strip()}")
    for s in SECTIONS:
        seen: list[str] = []
        comments[s] = [c for c in comments[s] if not (c in seen or seen.append(c))]
    return head, blocks, comments, twice


def join(head: list[str], blocks: dict[str, dict[str, str]], comments: dict[str, list[str]]) -> str:
    out = list(head)
    for s in SECTIONS:
        out += comments[s]
        out.append(f"{s}:\n" if blocks[s] else f"{s}: {{}}\n")
        out += [blocks[s][k] for k in sorted(blocks[s])]
    return "".join(out)


def sorted_text(text: str) -> str:
    """The same file with the keys of each map in alphabetical order."""
    head, blocks, comments, _ = split(text)
    return join(head, blocks, comments)


def order_problems(text: str) -> list[str]:
    head, blocks, _, twice = split(text)
    out = list(twice)
    for s in SECTIONS:
        keys = list(blocks[s])
        for before, after in zip(keys, keys[1:]):
            if after < before:
                out.append(f"{after}: comes after {before} in {s}; keys are kept in alphabetical "
                           "order (python3 -B .github/scripts/mistakes.py --sort)")
                break
    return out


def merge3(base: str, ours: str, theirs: str) -> str:
    """Both sides' lessons in one sorted file; ValueError when both sides
    changed one lesson in different ways."""
    hb, bb, _, _ = split(base)
    ho, bo, co, _ = split(ours)
    ht, bt, ct, _ = split(theirs)
    clash: list[str] = []
    blocks: dict[str, dict[str, str]] = {}
    for s in SECTIONS:
        blocks[s] = {}
        for k in sorted(set(bo[s]) | set(bt[s])):
            b, o, t = bb[s].get(k), bo[s].get(k), bt[s].get(k)
            if o == t or t == b:
                pick = o
            elif o == b:
                pick = t
            else:
                clash.append(f"{k} ({s})")
                continue
            if pick is not None:
                blocks[s][k] = pick
    if ho != ht and hb not in (ho, ht):
        clash.append("the lines above the maps")
    if clash:
        raise ValueError("both sides changed " + ", ".join(clash) + "; resolve these by hand")
    comments = {s: co[s] + [c for c in ct[s] if c not in co[s]] for s in SECTIONS}
    return join(ht if ho == hb else ho, blocks, comments)


def resolve_conflict(root: Path) -> int:
    """Write the merged MISTAKES.yaml while a merge has it in conflict."""
    def stage(n: int) -> str:
        done = subprocess.run(["git", "-C", str(root), "show", f":{n}:MISTAKES.yaml"],
                              capture_output=True, text=True)
        return done.stdout if done.returncode == 0 else ""
    ours, theirs = stage(2), stage(3)
    if not ours or not theirs:
        print("MISTAKES.yaml: not in conflict here, so there is nothing to resolve", file=sys.stderr)
        return 1
    try:
        text = merge3(stage(1), ours, theirs)
    except ValueError as e:
        print(f"MISTAKES.yaml: {e}", file=sys.stderr)
        return 1
    (root / "MISTAKES.yaml").write_text(text, encoding="utf-8")
    print("MISTAKES.yaml: kept the lessons of both sides")
    return 0


def resolve(ref: str, root: Path) -> str | None:
    """Return a problem with one enforcement ref, or None when it resolves."""
    if re.match(r"^(RT|OPT)-[A-Z0-9-]+$", ref):
        return None
    kind, _, rest = ref.partition(":")
    if kind in ("gate", "lint"):
        return None if (root / rest).is_file() else f"{ref}: no such file"
    if kind == "workflow":
        # The file alone says nothing: the step that is the guard can go and the file stay.
        path, _, name = rest.partition("::")
        if not name:
            return f"{ref}: a workflow ref is workflow:PATH::NAME, the name of the step or job that is the guard"
        f = root / path
        if not f.is_file():
            return f"{ref}: no such file"
        named = {unquote(n.strip()) for n in STEP.findall(f.read_text(encoding="utf-8"))}
        return None if name in named else f"{ref}: {path} has no step or job named {name!r}"
    if kind == "test":
        path, sep, name = rest.partition("::")
        if not sep or not name:
            return f"{ref}: a test ref is test:PATH::NAME"
        f = root / path
        if not f.is_file():
            return f"{ref}: no such file"
        if name not in f.read_text(encoding="utf-8", errors="replace"):
            return f"{ref}: {path} has no {name}"
        return None
    return f"{ref}: unknown kind (gate, lint, workflow, test, RT-, OPT-)"


def cited_keys(rev_range: str, root: Path) -> list[str]:
    out = subprocess.run(
        ["git", "-C", str(root), "log", "--format=%B%x00", rev_range],
        check=True, capture_output=True, text=True,
    ).stdout
    keys: list[str] = []
    for body in out.split("\0"):
        for k in TRAILER.findall(body):
            if k not in keys:
                keys.append(k)
    return keys


def stub(key: str) -> tuple[str, str]:
    return (
        f"  {key}:\n  - {TODO}\n",
        f"  {key}:\n    cause: {TODO}\n    prevention: {TODO}\n    guards: [{TODO}]\n",
    )


def add_stubs(text: str, keys: list[str]) -> str:
    """Add a stub enforcement row and lesson for each key, each at its place
    in alphabetical order, leaving every existing lesson byte for byte."""
    lines = text.splitlines(keepends=True)

    def insert(section: str, block: str) -> None:
        start = next(i for i, l in enumerate(lines) if l.startswith(f"{section}:"))
        if "{}" in lines[start]:
            lines[start] = f"{section}:\n"
        end = start + 1
        while end < len(lines) and (lines[end].startswith(" ") or not lines[end].strip()):
            end += 1
        while end > start + 1 and not lines[end - 1].strip():
            end -= 1
        lines.insert(end, block)

    for key in keys:
        enf, les = stub(key)
        insert("enforcement", enf)
        insert("lessons", les)
    return sorted_text("".join(lines))


def check(root: Path, rev_range: str | None, write_stubs: bool) -> list[str]:
    path = root / "MISTAKES.yaml"
    text = path.read_text(encoding="utf-8")
    enforcement, lessons = parse(text)
    if rev_range:
        missing = [k for k in cited_keys(rev_range, root) if k not in lessons]
        if missing and write_stubs:
            text = add_stubs(text, missing)
            path.write_text(text, encoding="utf-8")
            enforcement, lessons = parse(text)
            print(f"mistakes: added stub lessons for {', '.join(missing)}; fill them in", file=sys.stderr)
        elif missing:
            return [f"Mistake: {k} is cited by a commit but MISTAKES.yaml has no lesson (run with --add-stubs)" for k in missing]
    problems: list[str] = order_problems(text) + yaml_problems(text)
    for k in sorted(set(enforcement) - set(lessons)):
        problems.append(f"{k}: in enforcement but has no lesson")
    for k in sorted(set(lessons) - set(enforcement)):
        problems.append(f"{k}: a lesson with no enforcement refs, so nothing stops it coming back")
    for k, lesson in lessons.items():
        for field in ("cause", "prevention"):
            v = lesson.get(field, "")
            if not v or v == TODO:
                problems.append(f"{k}: {field} is {'missing' if not v else 'still TODO'}")
    for k, refs in enforcement.items():
        if not refs:
            problems.append(f"{k}: no enforcement refs")
        for ref in refs:
            if ref == TODO:
                problems.append(f"{k}: enforcement ref is still TODO")
                continue
            p = resolve(ref, root)
            if p:
                problems.append(f"{k}: {p}")
    return problems


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--commits", help="git rev range whose Mistake: trailers must have lessons")
    ap.add_argument("--add-stubs", action="store_true", help="write a TODO lesson for each missing key")
    ap.add_argument("--sort", action="store_true", help="rewrite MISTAKES.yaml with its keys in order")
    ap.add_argument("--resolve", action="store_true", help="resolve a merge conflict in MISTAKES.yaml")
    ap.add_argument("--root", default=None, help="repository root (default: git toplevel)")
    a = ap.parse_args(argv)
    root = Path(a.root) if a.root else Path(subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], check=True, capture_output=True, text=True).stdout.strip())
    if a.resolve:
        return resolve_conflict(root)
    if a.sort:
        path = root / "MISTAKES.yaml"
        path.write_text(sorted_text(path.read_text(encoding="utf-8")), encoding="utf-8")
    problems = check(root, a.commits, a.add_stubs)
    for p in problems:
        print(f"MISTAKES.yaml: {p}", file=sys.stderr)
    if not problems:
        print("MISTAKES.yaml: every lesson has a guard that exists")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
