#!/usr/bin/env python3
"""Resolve a merge conflict in which both sides only added whole lines at the same place.

    python3 -B keep_both.py FILE        # in the clone where the merge stopped

Two pull requests that each add a row to one table or list conflict, though
both rows belong there. land-pr.sh runs this on the files of LISTS and nothing
else. It takes the conflict with the common version between the two sides: when
that part is empty, nobody changed or removed anything, and both additions
stay, the branch's first. If one place is not like that, the file is left as it
was and the exit code is 1: a person decides.

The order may still be wrong (stack/test.sh wants a crate after those it uses).
CI runs on the result before anything merges.
"""

import subprocess
import sys
from pathlib import Path

LISTS = ("NAMING.yaml", "stack/README.md", "stack/test.sh", "stack/controls.py")
OURS, BASE, THEIRS, END = "<<<<<<<", "|||||||", "=======", ">>>>>>>"


def joined(ours, theirs, by_line):
    """Both additions, with nothing twice."""
    if ours == theirs:
        return ours
    if by_line:
        return ours + [line for line in theirs if line not in ours]
    return ours + theirs


def resolve(text, by_line=True):
    """The text with both sides' additions, or None when a side changed something."""
    out, part, sides = [], None, {}
    for line in text.splitlines(True):
        mark = line[:7] if line[7:8] in ("", " ", "\n") else ""
        if part is None and mark == OURS:
            part, sides = OURS, {OURS: [], BASE: None, THEIRS: []}
        elif part == OURS and mark == BASE:
            part, sides[BASE] = BASE, []
        elif part in (OURS, BASE) and mark == THEIRS:
            part = THEIRS
        elif part == THEIRS and mark == END:
            if sides[BASE] is None or sides[BASE]:
                return None
            out += joined(sides[OURS], sides[THEIRS], by_line)
            part = None
        elif part is not None:
            sides[part].append(line)
        else:
            out.append(line)
    return None if part is not None else "".join(out)


def main(argv):
    if len(argv) != 1 or argv[0] not in LISTS:
        print("keep_both: name one of " + ", ".join(LISTS), file=sys.stderr)
        return 2
    path = argv[0]
    # The file as the merge left it may lack the common version, which tells an addition from a change.
    subprocess.run(["git", "checkout", "-q", "--conflict=diff3", "--", path], check=True)
    # A row of a program spans lines that look alike, so only whole additions are compared there.
    text = resolve(Path(path).read_text(encoding="utf-8"), by_line=not path.endswith(".py"))
    if text is None:
        print(f"keep_both: {path}: both sides changed the same lines", file=sys.stderr)
        return 1
    if path.endswith(".py"):
        try:
            compile(text, path, "exec")
        except SyntaxError as e:
            print(f"keep_both: {path}: the two additions don't fit together: {e}", file=sys.stderr)
            return 1
    Path(path).write_text(text, encoding="utf-8")
    subprocess.run(["git", "add", "--", path], check=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
