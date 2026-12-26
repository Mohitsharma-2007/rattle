#!/usr/bin/env python3
"""Check FORK-CHANGES.yaml against the real diff from upstream.

Every upstream file this fork edits or deletes must have an entry under
`files:` in FORK-CHANGES.yaml (one line of JSON each), and every entry must
name such a file. A rename counts as a
delete of the upstream name (the new name is a file the fork adds, which
needs no entry). Each entry needs a reason (`why`), and its `change` must match the
diff: `edited` for a changed file, `deleted` or `renamed to ...` for one
that is gone.

A file may have several rows, one reason each. A pull request that edits an
upstream file again adds a row of its own and leaves the rows that are there
alone: two pull requests that rewrite one row's `why` conflict, two that
each add a row do not. A row that repeats a reason an earlier row of the same file
gives (a `why` is split at "; ") is refused, and so are rows of one file
that disagree on `change`. --tidy leaves each reason where it was said
first; land-pr.sh runs it after a merge kept both sides' rows.

A pull request may put its rows in a file of its own, fork-changes/NAME.yaml,
in place of the end of FORK-CHANGES.yaml: the same `files:` line and the same
rows, nothing else. Rows added at the end of one list conflict between every
two open pull requests, and GitHub runs no CI on a pull request that
conflicts; two files with different names never conflict. The check reads
the list and then every such file in name order, as one list.

Usage: fork_changes.py UPSTREAM_REV (for example FETCH_HEAD after
`git fetch https://github.com/anthropics/rattle.git main`).
       fork_changes.py --tidy
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIST = "FORK-CHANGES.yaml"
PARTS = "fork-changes"


def changed_files(upstream, cwd=ROOT):
    """Upstream paths the fork changed, each with M, T or D; None if the merge conflicts.

    Judge the merge itself: a three-dot diff reads from one merge base and,
    with two (a criss-cross history), can hide a file the real merge changes.
    A conflicted merge writes a tree too, but not the merge's result: on a
    delete/modify conflict it keeps the file upstream modified, so a diff
    against it hides the fork's deletion. Such a tree is refused, not read.
    """
    tree = subprocess.run(["git", "merge-tree", "--write-tree", "--no-messages", upstream, "HEAD"],
                          cwd=cwd, capture_output=True, text=True)
    if tree.returncode == 1:
        return None
    if tree.returncode != 0 or not tree.stdout.split():
        raise subprocess.CalledProcessError(tree.returncode, tree.args, tree.stdout, tree.stderr)
    out = subprocess.run(
        ["git", "diff", "--name-status", "-z", "--no-renames", "--diff-filter=MDT", upstream, tree.stdout.split()[0]],
        cwd=cwd, check=True, capture_output=True).stdout.decode()
    fields = [f for f in out.split("\0") if f]
    return {fields[i + 1]: fields[i] for i in range(0, len(fields), 2)}


def entries(text):
    """Every row under `files:` in file order: (line number from 0, path, change, why)."""
    out, inside = [], False
    for number, line in enumerate(text.splitlines()):
        if line and not line[0].isspace() and not line.startswith("#"):
            inside = line.rstrip() == "files:"
            continue
        if inside and line.strip().startswith("- {"):
            entry = json.loads(line.strip()[2:])
            out.append((number, entry["path"], entry.get("change", "").strip(), entry.get("why", "").strip()))
    return out


def sources(root=ROOT):
    """[(name, text)]: the list, then each file of fork-changes/ in name order.
    Every text ends in a newline, so the texts joined are one list."""
    folder = root / PARTS
    paths = [root / LIST] + (sorted(folder.glob("*.yaml")) if folder.is_dir() else [])
    out = []
    for path in paths:
        text = path.read_text(encoding="utf-8")
        out.append((path.relative_to(root).as_posix(), text if text.endswith("\n") or not text else text + "\n"))
    return out


def where(found):
    """A function from a line number of the joined texts to (name, line number from 1 in that file)."""
    starts, total = [], 0
    for name, text in found:
        starts.append((total, name))
        total += len(text.splitlines())

    def at(number):
        start, name = [s for s in starts if s[0] <= number][-1]
        return name, number - start + 1
    return at


def part_problems(name, text):
    """What in a file of fork-changes/ is not the `files:` line, a comment or a row.
    A line the reader would skip is refused, so a row never goes unread."""
    out, opened = [], False
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        if not opened:
            opened = line == "files:"
            if not opened:
                out.append(f"{name} must start with the line `files:`, not {line[:40]!r}")
                break
            continue
        try:
            entry = json.loads(line[4:]) if line.startswith("  - {") else None
        except ValueError:
            entry = None
        if not isinstance(entry, dict) or not isinstance(entry.get("path"), str):
            out.append(f"{name} line {number} is not a row like the rows of {LIST}: {line[:40]!r}")
    if not opened and not out:
        out.append(f"{name} has no `files:` line")
    return out


def rows(text):
    """The entries under `files:`: path -> (change, every reason joined by "; ")."""
    out = {}
    for _, path, change, why in entries(text):
        if path in out:
            before = out[path][1]
            why = "; ".join(x for x in (before, why) if x)
        out[path] = (change, why)
    return out


def parts(why):
    """The reasons in one `why`, in order: it is split at "; "."""
    return [part.strip() for part in why.split("; ") if part.strip()]


def said_before(text):
    """{line number: reasons of that row which an earlier row of the same file already gives}."""
    seen, out = {}, {}
    for number, path, _, why in entries(text):
        mine = seen.setdefault(path, set())
        again = [part for part in parts(why) if part in mine]
        if again:
            out[number] = again
        mine.update(parts(why))
    return out


def row_problems(text, at=None):
    """What is wrong among the rows themselves, whatever the diff says.
    `at` (see where()) names the file of a line when the text is several files joined."""
    out = []
    again = said_before(text)
    change_of = {}
    for number, path, change, _ in entries(text):
        if number in again:
            line = f"line {number + 1}" if at is None else "{} line {}".format(*at(number))
            out.append(f"{path} has a row ({line}) that repeats a reason an earlier row of it "
                       f"gives ({again[number][0][:60]!r}): say each reason once (fork_changes.py --tidy)")
        if change_of.setdefault(path, change) != change:
            out.append(f"{path} has rows that disagree on its change: {change_of[path]!r} and {change!r}")
    return out


def tidy(text, again=None, first=0):
    """The same text with each reason of a file said once: a repeated reason
    leaves the later row, and a row left with no reason goes. For one file of
    several joined, `again` is said_before() of them all and `first` the
    number of this file's first line among them."""
    again = said_before(text) if again is None else again
    out = []
    for number, line in enumerate(text.splitlines(keepends=True), first):
        if number not in again:
            out.append(line)
            continue
        entry = json.loads(line.strip()[2:])
        left = [part for part in parts(entry.get("why", "")) if part not in again[number]]
        if left:
            entry["why"] = "; ".join(left)
            out.append("  - " + json.dumps(entry, ensure_ascii=False) + "\n")
    return "".join(out)


def problems(changed, listed):
    """Each way the list disagrees with the diff, as one message per problem."""
    out = []
    for path in sorted(changed.keys() - listed.keys()):
        out.append(f"{path} differs from upstream but has no row")
    for path in sorted(listed.keys() - changed.keys()):
        out.append(f"{path} has a row but no longer differs from upstream: remove the row")
    for path in sorted(changed.keys() & listed.keys()):
        change, why = listed[path]
        if not why:
            out.append(f"{path} has no reason in its why")
        gone = changed[path] == "D"
        if gone and not re.match(r"(deleted|renamed to)\b", change):
            out.append(f"{path} is gone from the fork, so its change must be 'deleted' or 'renamed to ...', not {change!r}")
        if not gone and change != "edited":
            out.append(f"{path} is changed, so its change must be 'edited', not {change!r}")
    return out


def main(argv):
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    return run(argv[0], ROOT)


def run(arg, root):
    found = sources(root)
    text = "".join(t for _, t in found)
    if arg == "--tidy":
        again, first, removed = said_before(text), 0, 0
        for name, before in found:
            after = tidy(before, again, first)
            first += len(before.splitlines())
            removed += len(before.splitlines()) - len(after.splitlines())
            if after != before:
                (root / name).write_text(after, encoding="utf-8")
        print(f"fork-changes: removed {removed} rows that only repeated a reason")
        return 0
    changed = changed_files(arg, cwd=root)
    if changed is None:
        print(f"::error file={LIST}::the merge with {arg} conflicts, so the fork's changes cannot be compared: "
              "a conflicted merge tree is not the merge's result. Resolve the conflict and run the check again")
        return 1
    listed = rows(text)
    shape = [m for name, part in found[1:] for m in part_problems(name, part)]
    messages = shape + row_problems(text, where(found)) + problems(changed, listed)
    for message in messages:
        print(f"::error file={LIST}::{message}")
    print(f"fork-changes: {len(changed)} upstream files changed, {len(listed)} rows, {len(found) - 1} files in {PARTS}/")
    return 1 if messages else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
