#!/usr/bin/env python3
"""Every file that Rattle's build files name is in the tree.

    python3 -B .github/scripts/rattle_refs.py

Rattle's compiler, logic, bootstrap, reference and examples are built from
source once a week, not on every pull request, because one build takes hours.
A renamed file, a deleted module or a mistyped label would so stay unseen for
days. This reads the names only, needs no compiler, and takes seconds:

  links     a symbolic link points at a tracked file or folder
  mounts    each folder that an antt-project.json mounts is there
  labels    each label in a BUILD.bazel names a package that is there, and in
            it a target or a file (or a name a computed `name` in it can make)
  modules   each "mod x;" of a .rt file outside a tests/ folder, and each
            "mod X" of a .antt file, has its file (a test may name a module
            that must not be found, or that its BUILD.bazel lays beside it)

What it does not say: that anything compiles, that a proof holds, or that a
name means what its reader expects. bootstrap.yml builds the compiler.
"""
from __future__ import annotations

import ast
import json
import os
import posixpath
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FOLDERS = ("rattle/", "x86-model/", "win-model/", "ptx-model/", "arm64-model/")

# Mounts of folders that a command writes and git ignores.
WRITTEN = re.compile(r"(^|/)build/mounts/")
# x86-model/env.sh makes this link to the lib folder of the antt it runs.
ANTT_LIB = "x86-model/antt.lib"

# This BUILD file is laid into the antt repository, so its labels are antt's.
OTHER_ROOT = {"rattle/bazel/antt.BUILD.bazel"}
LABEL = re.compile(r'"(//[^"\s]*|:[^"\s]+)"')
NAME = re.compile(r'\bname\s*=\s*"([^"]+)"')
# rattle/bazel/ makes these beside the target NAME.
MADE = ("_files", ".tests", ".dev", "_image", "_library")
# Bazel's own words, which name no target of ours.
BAZEL = re.compile(r"//(visibility|conditions):|__(pkg|subpackages)__$|[:/]$|[{%]|\.\.\.")
# A name put together in the file, as in name = mode + "_library": its expression
# tells which labels it can make, so the rest of the package is still checked.
COMPUTED = re.compile(r'\bname\s*=\s*(?=(?!")[\w(]|"[^"]*"\s*[%+])')
# An unknown part of a computed name can be any name.
ANY = ".*"

RT_MOD = re.compile(r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+(\w+);", re.M)
ANTT_MOD = re.compile(r"^(?:pub )?mod ([\w-]+)[ \t]*$", re.M)
# The harness is built from copies that a rule lays side by side.
LAID_OUT = ("rattle/bazel/harness/",)


class Tree:
    """The tracked files, with symbolic links followed."""

    def __init__(self, files, links, read):
        self.files, self.links, self.read = set(files), links, read
        self.folders = set()
        for f in self.files:
            f = posixpath.dirname(f)
            while f and f not in self.folders:
                self.folders.add(f)
                f = posixpath.dirname(f)

    def real(self, path):
        path = posixpath.normpath(path)
        for _ in range(40):
            parts = path.split("/")
            for i in range(1, len(parts) + 1):
                link = "/".join(parts[:i])
                if link in self.links:
                    path = posixpath.normpath(posixpath.join(posixpath.dirname(link), self.links[link], *parts[i:]))
                    break
            else:
                return path
        return path

    def has(self, path):
        path = self.real(path)
        return path in self.files or path in self.folders


def link_problems(tree):
    for link, to in sorted(tree.links.items()):
        if link.startswith(FOLDERS) and not tree.has(link):
            yield f"{link}: links to {to}, which is not in the tree"


def mount_problems(tree):
    for f in sorted(tree.files):
        if not f.startswith(FOLDERS) or posixpath.basename(f) != "antt-project.json" or "/third_party/" in f:
            continue
        for name, to in json.loads(tree.read(f)).get("mounts", {}).items():
            path = posixpath.normpath(posixpath.join(posixpath.dirname(f), to))
            if path == ANTT_LIB or path.startswith(ANTT_LIB + "/"):
                path = "antt/lib" + path[len(ANTT_LIB):]
            if not WRITTEN.search(path) and not tree.has(path):
                yield f"{f}: mounts {name} from {to}, which is not in the tree"


def expression(text, start):
    """The expression of `name = ...`, up to the end of its argument."""
    depth, quote = 0, None
    for i in range(start, len(text)):
        c = text[i]
        if quote:
            if c == quote:
                quote = None
        elif c in "\"'":
            quote = c
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            if not depth:
                return text[start:i]
            depth -= 1
            if not depth and text[start] in "([{":
                return text[start:i + 1]
        elif c in ",\n" and not depth:
            return text[start:i]
    return text[start:]


def name_pattern(node):
    """A regex for the names that a computed name expression can make."""
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        return re.sub(r"%[sd]", ANY, re.escape(node.value))
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
        return name_pattern(node.left) + name_pattern(node.right)
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
        return name_pattern(node.left)  # a format's values are already wildcards in its literal
    if isinstance(node, ast.JoinedStr):
        return "".join(ANY if isinstance(v, ast.FormattedValue) else name_pattern(v) for v in node.values)
    return ANY


def computed_patterns(text):
    """Regexes of the target names that the computed `name = ...` expressions can make."""
    clean = "\n".join(line.split("#")[0] for line in text.splitlines())
    out = []
    for m in COMPUTED.finditer(clean):
        expr = expression(clean, m.end()).strip()
        try:
            out.append(re.compile(name_pattern(ast.parse(expr, mode="eval").body)))
        except SyntaxError:
            out.append(re.compile(ANY))
    return out


def label_problems(tree):
    packages, computed = {}, {}
    for f in tree.files:
        if f.startswith("rattle/") and posixpath.basename(f) == "BUILD.bazel":
            text = tree.read(f)
            folder = posixpath.dirname(f)
            packages[folder] = set(NAME.findall(text))
            patterns = computed_patterns(text)
            if patterns:
                computed[folder] = patterns
    for f in sorted(tree.files):
        if not f.startswith("rattle/") or posixpath.basename(f) != "BUILD.bazel" or f in OTHER_ROOT:
            continue
        for number, line in enumerate(tree.read(f).splitlines(), 1):
            for label in LABEL.findall(line.split("#")[0]):
                if BAZEL.search(label):
                    continue
                if label.startswith("//"):
                    folder, _, name = label[2:].partition(":")
                    folder = posixpath.normpath("rattle/" + folder)
                    name = name or posixpath.basename(folder)
                else:
                    folder, name = posixpath.dirname(f), label[1:]
                folder = tree.real(folder)
                if any(p.fullmatch(name) for p in computed.get(folder, ())):
                    continue
                if folder not in packages:
                    yield f"{f}:{number}: {label}: there is no BUILD.bazel in {folder}"
                    continue
                names = packages[folder]
                patterns = computed.get(folder, ())
                made = any(
                    name.endswith(end)
                    and (name[:-len(end)] in names or any(p.fullmatch(name[:-len(end)]) for p in patterns))
                    for end in MADE
                )
                if name in names or made or tree.has(f"{folder}/{name}"):
                    continue
                yield f"{f}:{number}: {label}: {folder} has no such target or file"


def module_problems(tree):
    for f in sorted(tree.files):
        if not f.startswith(FOLDERS + ("antt/lib/",)) or "/third_party/" in f or f.startswith(LAID_OUT):
            continue
        stem, end = posixpath.splitext(f)
        if end not in (".rt", ".antt") or end == ".rt" and "tests" in f.split("/"):
            continue
        found = (RT_MOD if end == ".rt" else ANTT_MOD).findall(tree.read(f))
        if not found:
            continue
        # A linked file's modules lie beside the link or beside what it links to.
        stems = {stem, posixpath.splitext(tree.real(f))[0]}
        roots = set()
        for s in stems:
            folder, base = posixpath.split(s)
            roots.add(s)
            if end == ".rt":
                roots.add(posixpath.join(folder, base.removesuffix(".windows")))
                if base in ("lib", "main", "mod"):
                    roots.add(folder)
            else:
                if base == "Lib":
                    roots.add(folder)
                # A crate's lemmas lie in lemmas/ or, when a spec reaches them, in specs/Lemmas/.
                if "/specs/Lemmas" in s:
                    roots.add(s.replace("/specs/Lemmas", "/lemmas", 1))
        ends = (".rt", ".rs", "/mod.rt", "/mod.rs", ".windows.rt") if end == ".rt" else (".antt", "/Lib.antt")
        for name in sorted(set(found)):
            # "mod _" opens a nameless module in the file itself.
            if name != "_" and not any(tree.has(f"{root}/{name}{e}") for root in roots for e in ends):
                yield f"{f}: mod {name} has no file"


def problems(tree):
    return [p for part in (link_problems, mount_problems, label_problems, module_problems) for p in part(tree)]


def checkout(root=ROOT):
    """The tracked files that are on disk: a file deleted but not committed is gone."""
    out = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], check=True, capture_output=True).stdout
    files = [f for f in out.decode().split("\0") if f and os.path.lexists(root / f)]
    links = {f: os.readlink(root / f).replace(os.sep, "/") for f in files if (root / f).is_symlink()}

    def read(f):
        return (root / f).read_text(encoding="utf-8")

    return Tree(files, links, read)


def main():
    found = problems(checkout())
    for p in found:
        print(p)
    if found:
        print(f"{len(found)} names in Rattle's build files point at nothing")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
