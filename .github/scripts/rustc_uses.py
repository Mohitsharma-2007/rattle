#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The calls of rustc and cargo in our scripts may only become fewer.

Open Rattle is built with the Rattle compiler. What still starts rustc is what the Rattle build cannot do yet,
and each such call goes when it can. This counts them in the tracked scripts, workflows and programs of a commit,
builds nothing, and with --base REF refuses:

- more: the commit has more calls than REF;
- returned: a file that REF has with no call has one now, even where another file lost one.

.github/rustc-places.json says of every file that still has a call where it runs on the runners, what blocks the Rattle
build there and what removes it. The list is exact both ways, and with --base REF it only gets shorter. A place with
`leaves_after` is one that the Rattle build has to replace with proof: its files lose their calls only when the lists
of known failures in the script it names are empty, and the row of .github/rattle-compiler.json it names is required
and has passed on that many commits of main in a row (rattle_compiler.py record).

Not counted: antt/, the proof checker, which is Rust; rattle/bootstrap.sh and rattle/bootstrap/, which build it;
and a cargo call elsewhere whose line names antt. "cargo rattle" is our own tool and no call of cargo.

    python3 -B .github/scripts/rustc_uses.py [--base REF] [--list] [--under FOLDER/]

--under counts one folder only: "--under stack/" says how far the stack is from being built by Rattle alone.
"""
import json
import re
import subprocess
import sys

import rattle_compiler

PLACES = ".github/rustc-places.json"
EXEMPT = ("antt/", "rattle/bootstrap/", "rattle/bootstrap.sh")
CARGO_COMMANDS = "add|bench|build|check|clippy|doc|fetch|fmt|install|metadata|miri|run|rustc|test|tree|update|vendor"
# As a word of a shell line, with an argument that a sentence would not have.
SHELL = re.compile(r"(?<![\w./\"'-])(?:rustc(?=\s+(?:-|\"?\$|@))|cargo(?=\s+(?:\+\S+\s+)?(?:-|(?:" + CARGO_COMMANDS
                   + r")\b)))|(?<=:-)rustc(?=\})")
# As the program of a list, of a call that takes its arguments, or of a Command; or as a shell line in quotes,
# where a bracket after the command makes it the name of a CI job: "cargo test (Windows)".
QUOTED = re.compile(r"(?:(?:\[|^\s*|\bprogram: |\bCommand::new\(|\bRUSTC[\"'], )[\"']|\([\"'](?=\w+[\"'], *&?[\[\"']))"
                    r"(?:rustc|cargo)(?=[\"'](?!\]))|(?<=[\"'])(?:rustc(?=\s+-)|cargo(?=\s+(?:-|(?:"
                    + CARGO_COMMANDS + r")\b(?! \())))")
KINDS = {"sh": SHELL, "bash": SHELL, "ps1": SHELL, "yml": SHELL, "yaml": SHELL, "bzl": SHELL,
         "py": QUOTED, "rs": QUOTED, "rt": QUOTED}


def kind(path, text):
    """The pattern for a file, or None for one that starts no program (prose, data)."""
    name = path.rsplit("/", 1)[-1]
    if "." in name:
        found = KINDS.get(name.rsplit(".", 1)[1])
        return None if name.endswith((".yml", ".yaml")) and not path.startswith(".github/workflows/") else found
    first = text.split("\n", 1)[0]
    return None if not first.startswith("#!") else QUOTED if "python" in first else SHELL


def calls(path, text):
    """The lines of a file that call rustc or cargo, one entry a call."""
    pattern = None if path.startswith(EXEMPT) else kind(path, text)
    out = []
    for n, line in enumerate(text.splitlines(), 1) if pattern else ():
        line = re.sub(r"(^|\s)(#|//)(\s.*)?$|^\s*(- )?name: .*", "", line)
        for m in pattern.finditer(line):
            if "cargo" not in m.group() or not re.search(r"\bantt\b", line):
                out.append(f"{path}:{n}: {line.strip()[:120]}")
    return out


def problems(old, new):
    """What a change makes worse: old and new are path -> its calls, with every scanned path of the commit in old."""
    was, now, out = sum(map(len, old.values())), sum(map(len, new.values())), []
    if now > was:
        out.append(f"more: {now} calls of rustc or cargo, and {was} before")
    for path in sorted(new):
        if new[path] and path in old and not old[path]:
            out.append(f"returned: {path} had no call of rustc or cargo and has one again")
    return out


def place_problems(new, places):
    """Where the list and the calls differ: new is path -> its calls, places the rows of the list."""
    out, rows = [], {}
    for place in places:
        for key in ("runs", "blocked_by", "removed_by"):
            if not place.get(key):
                out.append(f"places: `{place.get('name')}` does not say `{key}`")
        for path in place.get("files", []):
            if path in rows:
                out.append(f"places: {path} is in two rows")
            rows[path] = place
            if not new.get(path):
                out.append(f"places: {path} has no call of rustc or cargo left, so it leaves `{place.get('name')}`")
    for path in sorted(new):
        if new[path] and path not in rows:
            out.append(f"places: {path} calls rustc or cargo, and no row of {PLACES} says where it runs and what removes it")
    return out


def known(text):
    """How many entries the lists of known failures of a script hold (KNOWN_NAME=( "entry" ... ))."""
    return sum(len(re.findall(r'^\s+"', body, re.M)) for body in re.findall(r"^KNOWN_\w+=\(\n(.*?)^\)", text, re.M | re.S))


def left_problems(old, new, old_places, new_places, text_of, record):
    """What is wrong with how the list changed since the base. text_of(path) reads a file of the commit, and
    record(target, enough) counts the commits of main in a row that passed the Rattle job of a row."""
    out = []
    was, now = (sum(len(place.get("files", [])) for place in places) for places in (old_places, new_places))
    if old_places and now > was:
        out.append(f"places: the list names {now} files, and {was} before: it only gets shorter")
    for place in old_places:
        rule = place.get("leaves_after")
        gone = [path for path in place.get("files", []) if old.get(path) and not new.get(path)]
        if not rule or not gone:
            continue
        left = known(text_of(rule["lists"]))
        if left:
            out.append(f"left: {gone[0]} stops calling rustc, and {rule['lists']} still lists {left} known failures under Rattle")
        passed = record(rule["target"], rule["green_commits"])
        if passed < rule["green_commits"]:
            out.append(f"left: {gone[0]} stops calling rustc, and the Rattle job of {rule['target']} has passed on {passed} commits "
                       f"of main in a row, not {rule['green_commits']}")
    return out


def places_of(ref):
    text = git("show", f"{ref}:{PLACES}", ok=(0, 128))
    return json.loads(text)["places"] if text else []


def git_bytes(*args, ok=(0,), said=None):
    done = subprocess.run(["git", *args], capture_output=True, input=said)
    if done.returncode not in ok:
        raise SystemExit(f"rustc_uses: git {args[0]} failed: {done.stderr.decode(errors='replace').strip()[:300]}")
    return done.stdout


def git(*args, ok=(0,)):
    return git_bytes(*args, ok=ok).decode("utf-8", "replace")


def texts(ref, paths):
    """The files of a commit, read by one git for all of them: one each costs seconds in a check that every landing waits for."""
    out = git_bytes("cat-file", "--batch", said="".join(f"{ref}:{path}\n" for path in paths).encode())
    at = 0
    for path in paths:
        head = out.index(b"\n", at)
        at = head + 1 + int(out[at:head].split()[-1]) + 1  # "HASH blob SIZE", the bytes, a line end
        yield path, out[head + 1:at - 1].decode("utf-8", "replace")


def tree(ref, under=""):
    """path -> its calls, for every tracked file of a commit; only the files that name one are read."""
    found = {f: [] for f in git("ls-tree", "-rz", "--name-only", ref).split("\0") if f.startswith(under) and f}
    named = [line.partition(":")[2] for line in git("grep", "-lIzE", "rustc|cargo", ref, ok=(0, 1)).split("\0")]
    for path, text in texts(ref, [p for p in named if p in found and not p.startswith(EXEMPT)]):
        found[path] = calls(path, text)
    return found


def main(argv):
    def option(name):
        return argv[argv.index(name) + 1] if name in argv else None
    under = option("--under") or ""
    new = tree("HEAD", under)
    if "--list" in argv:
        print("\n".join(line for path in sorted(new) for line in new[path]))
    base = option("--base")
    old = tree(base, under) if base else new
    wrong = problems(old, new)
    if not under:
        places = places_of("HEAD")
        wrong += place_problems(new, places)
        if base:
            data = rattle_compiler.load()
            wrong += left_problems(old, new, places_of(base), places, lambda path: git("show", f"HEAD:{path}"),
                                   lambda target, enough: rattle_compiler.record(data, target, enough))
    for line in wrong:
        print(f"rustc_uses: {line}", file=sys.stderr)
    if any(line.startswith(("more", "returned")) for line in wrong):
        before = {line.split(": ", 1)[1] for lines in old.values() for line in lines}
        for path in sorted(new):
            for line in new[path]:
                if line.split(": ", 1)[1] not in before:
                    print(f"rustc_uses:   {line}", file=sys.stderr)
        print("rustc_uses: build it with the Rattle compiler (stack/rattle.sh); rustc builds antt/ and nothing new",
              file=sys.stderr)
    if wrong:
        return 1
    print(f"rustc_uses: ok ({sum(map(len, new.values()))} calls of rustc or cargo left, "
          f"in {sum(map(bool, new.values()))} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
