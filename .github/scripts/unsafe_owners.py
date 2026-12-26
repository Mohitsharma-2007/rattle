#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""A Cargo package that is built into a program with trusted code has an owner, or forbids unsafe code.

A path with no owner in .github/CODEOWNERS merges with no maintainer once its
checks pass (automerge_gate.py). For safe Rust that has a bound: what such a
crate gets wrong, the code that uses it can still refuse. Unsafe code has
none. One wrong line there can change what any code of the same program does,
the kernel's too, and no test need see it. The merge bot holds a line that
says `unsafe`, but the wrong line need not say it: it can be the bound that
an unsafe block trusts, checked in the safe code beside it. antt/devloop.sh
lists the crate roots that may hold unsafe code and asks for no owner, and
three of the six had none until #1541. So:

    A package that is built into a program together with an owned package
    has an owner for each of its files, unless its library, each of its
    programs and its build script forbid unsafe code.

Two packages are built into one program when one depends on the other, or a
third one on both. The dependencies are the `path` ones of a Cargo.toml, a
build script's too. A test's own are left out: no test is shipped. Where a
path leads to no package of the tree, the name says which one is meant:
rattle/bootstrap/image is built in a copy that has antt/ in another place. A
dependency that neither leads to fails the check, and so does a `[patch]` or
a `[replace]` with a path, so none goes unread.

A crate root forbids unsafe code when its first line that is neither blank
nor a `//` comment is exactly `#![forbid(unsafe_code)]`. Nothing can hide
that line, as a block comment or a string could hide one further down.

What it does not see: unsafe code that the macro of another crate brings.
The compiler says nothing of `unsafe` in the expansion of a macro that
another crate exports, even under `forbid`. So two crates with no owner can
each begin with the attribute and still put unsafe code into a program: one
writes it in the body of a macro that it exports, the other uses the macro.
This check reads the attribute and no more. The merge bot holds a line of
Rust that says `unsafe`, which catches the plain form of such a macro. Nor
does this check follow an `include!` or a `#[path]` out of a package's folder.
And it reads Cargo packages alone: Rust that is built without Cargo is not
looked at.

So it is a tripwire, as the Miri records are: it stops a crate from taking
unsafe code of its own and keeping no owner. It is no proof that a program
holds none.

    python3 -B .github/scripts/unsafe_owners.py          # check the tree
    python3 -B .github/scripts/unsafe_owners.py --list   # each package, and why it passes

It needs Python 3.11, whose standard library reads TOML.
"""
import posixpath
import re
import subprocess
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # before Python 3.11: the tests that read no Cargo.toml still run
    tomllib = None

sys.path.insert(0, str(Path(__file__).resolve().parent))
from automerge_gate import owned, owner_rules  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
FORBID = "#![forbid(unsafe_code)]"
# (Cargo takes the name with an underscore too, but for the newest edition.)
OWN_DEPENDENCIES = ("dependencies", "build-dependencies", "build_dependencies")
PROGRAM = re.compile(r"src/bin/[^/]+(\.rs|/main\.rs)")


def forbids_unsafe(text):
    """True when the first line that is neither blank nor a `//` comment is the attribute, and nothing else."""
    for line in text.split("\n"):
        line = line.strip()
        if line and not line.startswith("//"):
            return line == FORBID
    return False


def joined(folder, path):
    return posixpath.normpath(posixpath.join(folder, path))


def workspace_of(folder, manifests):
    """The folder of the workspace that a package takes dependencies from, or None."""
    named = manifests[folder]["package"].get("workspace")
    if named is not None:
        return joined(folder, named)
    while "workspace" not in manifests.get(folder, {}):
        if not folder:
            return None
        folder = posixpath.dirname(folder)
    return folder


def uses(folder, manifests, named):
    """The packages that one is built with, and the names of the dependencies that lead to none.

    named: a package's name -> the folders of those that have it.
    """
    doc, top = manifests[folder], workspace_of(folder, manifests)
    given = manifests.get(top, {}).get("workspace", {}).get("dependencies", {})
    found, lost = set(), []
    for table in (doc, *doc.get("target", {}).values()):
        for name, said in [item for kind in OWN_DEPENDENCIES for item in table.get(kind, {}).items()]:
            base = folder
            if isinstance(said, dict) and said.get("workspace"):
                base, said = top, given.get(name)
            if isinstance(said, dict) and "path" in said:
                there = joined(base, said["path"])
                if "package" in manifests.get(there, {}):
                    found.add(there)
                elif said.get("package", name) in named:
                    found |= named[said.get("package", name)]
                else:
                    lost.append(name)
            elif said is None:  # the workspace does not give it
                lost.append(name)
    return found, lost


def moved(doc):
    """The names that a `[patch]` or a `[replace]` leads to a path."""
    tables = (*doc.get("patch", {}).values(), doc.get("replace", {}))
    return [name for table in tables for name, said in table.items() if isinstance(said, dict) and "path" in said]


def build_scripts(folder, doc, files):
    """The files that Cargo runs before it compiles a package: `build.rs`, unless `build` says otherwise."""
    said = doc.get("package", {}).get("build")
    if isinstance(said, str):
        said = [said]
    if isinstance(said, list):
        return {joined(folder, path) for path in said if isinstance(path, str)}
    usual = joined(folder, "build.rs")
    return {usual} if said is True or (said is None and usual in files) else set()


def roots(folder, doc, files, programs):
    """The files that a package's library, its programs and its build script begin with."""
    here = folder + "/" if folder else ""
    usual = {here + "src/lib.rs", here + "src/main.rs"} & files
    usual |= {f for f in programs if f.startswith(here) and PROGRAM.fullmatch(f[len(here):])}
    return sorted(usual | build_scripts(folder, doc, files)
                  | {joined(folder, t["path"]) for t in (doc.get("lib", {}), *doc.get("bin", [])) if "path" in t})


def files_by_package(files, folders):
    """folder -> its tracked files: those under it and under no package within it."""
    out = {d: [] for d in folders}
    for f in files:
        d = posixpath.dirname(f)
        while d and d not in out:
            d = posixpath.dirname(d)
        if d in out:
            out[d].append(f)
    return out


def all_used(folder, used):
    """folder with every package that it depends on, directly or not."""
    seen, todo = {folder}, [folder]
    while todo:
        for other in used[todo.pop()] - seen:
            seen.add(other)
            todo.append(other)
    return seen


def judged(files, manifests, read, rules):
    """Each package as (folder, verdict, why). A verdict is `apart`, `owned`, `safe` or `UNOWNED`.

    What this check cannot follow adds a row of its own, with the verdict `UNREAD`.

    files: the tracked paths; manifests: folder -> its Cargo.toml as a dict; read(path): a file's text.
    """
    packages = sorted(d for d, doc in manifests.items() if "package" in doc)
    unread = [(d, "UNREAD", "its Cargo.toml has no package and no workspace that this check can read")
              for d, doc in sorted(manifests.items()) if not {"package", "workspace"} & set(doc)]
    unread += [(d, "UNREAD", f"it leads {name} to a path with [patch] or [replace], which this check does not follow")
               for d, doc in sorted(manifests.items()) for name in moved(doc)]
    named, used, begins = {}, {}, {}
    for d in packages:
        named.setdefault(manifests[d]["package"].get("name"), set()).add(d)
    tracked, programs = set(files), [f for f in files if "src/bin/" in f]
    for d in packages:
        used[d], lost = uses(d, manifests, named)
        unread += [(d, "UNREAD", f"its dependency {name} leads to no package of the tree") for name in lost]
        begins[d] = roots(d, manifests[d], tracked, programs)
    mine = {d: fs + begins[d] for d, fs in files_by_package(files, packages).items()}
    trusted = {d for d in packages if any(owned(f, rules) for f in mine[d])}
    with_trusted = {}
    for top in packages:
        program = all_used(top, used)
        for d in program:
            if program & trusted and d not in with_trusted:
                with_trusted[d] = (top, sorted(program & trusted)[0])
    out = []
    for d in packages:
        open_roots = [r for r in begins[d] if r not in tracked or not forbids_unsafe(read(r))]
        if d not in with_trusted:
            out.append((d, "apart", "no program has it together with an owned package"))
        elif all(owned(f, rules) for f in mine[d]):
            out.append((d, "owned", "each of its files has an owner"))
        elif begins[d] and not open_roots:
            out.append((d, "safe", f"{len(begins[d])} crate root(s) forbid unsafe code"))
        else:
            top, other = with_trusted[d]
            if top == d:
                why = f"it is built with the owned {other}"
            elif top == other:
                why = f"the owned {top} is built with it"
            else:
                why = f"{top} is built with it and with the owned {other}"
            if open_roots:
                why += f", and {', '.join(open_roots)} does not begin with {FORBID}"
            else:
                why += (", and it has no library or program that this check can find (one of tests alone takes "
                        "owned code as [dev-dependencies])")
            out.append((d, "UNOWNED", why))
    return out + unread


def parsed(text):
    """A Cargo.toml as a dict, which is empty for one that is no TOML."""
    try:
        return tomllib.loads(text)
    except tomllib.TOMLDecodeError:
        return {}


def tree():
    """The tracked files of the checkout, its Cargo.toml files as dicts, and how to read a file."""
    listed = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True).stdout
    files = [f for f in listed.decode("utf-8", "surrogateescape").split("\0") if f]
    read = lambda path: (ROOT / path).read_text(encoding="utf-8", errors="replace")  # noqa: E731
    manifests = {posixpath.dirname(f): parsed(read(f)) for f in files if posixpath.basename(f) == "Cargo.toml"}
    return files, manifests, read


def main(argv):
    if argv not in ([], ["--list"]):
        print(__doc__, file=sys.stderr)
        return 2
    if tomllib is None:
        print("unsafe-owners: this needs Python 3.11 or newer", file=sys.stderr)
        return 2
    files, manifests, read = tree()
    rows = judged(files, manifests, read, owner_rules(read(".github/CODEOWNERS")))
    bad = [r for r in rows if r[1] in ("UNOWNED", "UNREAD")]
    for folder, verdict, why in rows if argv else bad:
        print(f"{verdict:8} {folder}: {why}")
    unowned = sum(r[1] == "UNOWNED" for r in bad)
    if unowned:
        print(f"unsafe-owners: {unowned} package(s) may hold unsafe code that the merge bot would merge with no "
              "maintainer. Give each an owner in .github/CODEOWNERS, among the trusted base, "
              f"or begin its crate roots with {FORBID}.", file=sys.stderr)
    if len(bad) > unowned:
        print(f"unsafe-owners: {len(bad) - unowned} thing(s) went unread, so this check cannot tell what is built "
              "with what. Write the dependency as a path to its package, or teach this script to follow it.",
              file=sys.stderr)
    if bad:
        return 1
    print(f"unsafe-owners: {len(rows)} packages, and each that is built with owned code has an owner or forbids "
          "unsafe code")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
