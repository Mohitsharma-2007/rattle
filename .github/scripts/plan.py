#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""One place for each part of the plan, and a check that they do not drift.

  What to build      an issue
  Is it done         its row in FUNCTIONALITY-CHECKLIST.yaml
  Who works on it    the issue's assignee and its `claimed` label
  In what order      PLAN.yaml, top to bottom
  Far ahead          ROADMAP.yaml (targets and tiers; it holds no order of
                     current work)
  Chores             TODO.yaml (work with no feature row; each names its issue)

  plan.py --check                  what the files alone can show
  plan.py --check --issues FILE    also: nothing points at a closed issue.
                                   FILE is `gh issue list --state all --limit
                                   5000 --json number,state`
  PR_BODY=... plan.py --check      also: an issue this pull request closes
                                   ("Closes #12") is left behind by nothing
  plan.py --check --commits RANGE  the same for the messages of its commits:
                                   GitHub closes the issues they name as well

What it refuses:
  - a PLAN.yaml goal without an issue number, or an issue named twice there
  - an order of current work in ROADMAP.yaml (a section whose name starts with
    "now"): on 22 Dec 2026 it named two closed issues and disagreed with
    PLAN.yaml and with the "Start here" issue
  - a TODO.yaml item that names no issue (#N) in its task
  - an open ("No") checklist row, a PLAN.yaml goal or a TODO.yaml item that
    points at an issue which is closed, or which this pull request closes.
    Thirteen open rows pointed at closed issues on 22 Dec 2026: the work was
    done or dropped, the issue was closed, and the row still said "No"

Standard library only.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import functionality_checklist  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
CLOSING = re.compile(r"(?i)\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?)\s*:?\s+((?:openrattleorg/rattle)?#\d+(?:\s*(?:,|and)\s*(?:openrattleorg/rattle)?#\d+)*)")
NUMBER = re.compile(r"#(\d+)")


def plan_goals(text: str) -> list[tuple[int | None, str]]:
    """(issue, goal) of each PLAN.yaml goal, in the file's order."""
    goals: list[tuple[int | None, str]] = []
    inside = False
    for line in text.splitlines():
        if not line.startswith(" ") and line.strip():
            inside = line.startswith("goals:")
            continue
        if not inside:
            continue
        stripped = line.strip()
        if stripped.startswith("- "):
            goals.append((None, ""))
            stripped = stripped[2:]
        if not goals:
            continue
        key, _, value = stripped.partition(":")
        issue, goal = goals[-1]
        if key == "issue":
            goals[-1] = (int(value) if value.strip().isdigit() else None, goal)
        elif key == "goal":
            goals[-1] = (issue, value.strip())
    return goals


def todo_items(text: str) -> list[tuple[str, list[int]]]:
    """(id, issues named in its task) of each TODO.yaml item."""
    items: list[tuple[str, list[int]]] = []
    for block in re.split(r"(?m)^- id:", text)[1:]:
        name = block.splitlines()[0].strip()
        task = re.search(r"(?ms)^  task:(.*?)(?=^  \w+:|\Z)", block)
        items.append((name, [int(n) for n in NUMBER.findall(task[1] if task else "")]))
    return items


def roadmap_orders(text: str) -> list[str]:
    """Sections of ROADMAP.yaml that set an order of current work."""
    return re.findall(r"(?m)^  (now[\w-]*):", text)


def closes(body: str) -> set[int]:
    """Issues that a pull request's description or a commit's message closes with a GitHub keyword."""
    found: set[int] = set()
    for group in CLOSING.findall(body or ""):
        found.update(int(n) for n in NUMBER.findall(group))
    return found


def messages(commits: str, root: Path = ROOT) -> str:
    """The messages of a range of commits."""
    return subprocess.run(["git", "log", "--format=%B", commits, "--"], cwd=root, check=True, capture_output=True, text=True).stdout


def pointers(root: Path) -> list[tuple[str, int]]:
    """(what points, issue) for every open row, goal and chore."""
    out: list[tuple[str, int]] = []
    for issue, goal in plan_goals((root / "PLAN.yaml").read_text()):
        if issue is not None:
            out.append((f"PLAN.yaml goal {goal[:50]!r}", issue))
    for name, issues in todo_items((root / "TODO.yaml").read_text()):
        out.extend((f"TODO.yaml item {name}", n) for n in issues)
    _, rows = functionality_checklist.parse((root / functionality_checklist.NAME).read_text())
    for row in rows:
        if row.get("openrattle") == "No" and isinstance(row.get("issue"), int):
            out.append((f"{functionality_checklist.NAME} open row {row.get('id')}", row["issue"]))
    return out


def problems(root: Path, closed: set[int] = frozenset(), closing: set[int] = frozenset()) -> list[str]:
    out: list[str] = []
    goals = plan_goals((root / "PLAN.yaml").read_text())
    if not goals:
        out.append("PLAN.yaml: no goals; it is the one place that orders current work")
    seen: set[int] = set()
    for issue, goal in goals:
        if issue is None:
            out.append(f"PLAN.yaml: goal {goal[:50]!r} names no issue number")
        elif issue in seen:
            out.append(f"PLAN.yaml: issue #{issue} is named twice")
        else:
            seen.add(issue)
    for section in roadmap_orders((root / "ROADMAP.yaml").read_text()):
        out.append(f"ROADMAP.yaml: section {section} orders current work; the order is PLAN.yaml alone")
    for name, issues in todo_items((root / "TODO.yaml").read_text()):
        if not issues:
            out.append(f"TODO.yaml: item {name} names no issue (#N) in its task")
    for what, issue in pointers(root):
        if issue in closed:
            out.append(f"{what} points at #{issue}, which is closed: finish the row, or point it at the open issue that holds the rest")
        elif issue in closing:
            out.append(f"{what} points at #{issue}, which this pull request closes, in its text or in a commit's message: settle it in the same pull request, or do not close the issue")
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--check", action="store_true", required=True)
    ap.add_argument("--issues", help="JSON list of {number, state} for every issue")
    ap.add_argument("--commits", help="git rev range of the change, whose messages may close issues")
    args = ap.parse_args(argv)
    closed: set[int] = set()
    if args.issues:
        closed = {i["number"] for i in json.loads(Path(args.issues).read_text()) if i["state"].upper() == "CLOSED"}
    closing = closes(os.environ.get("PR_BODY", "")) | closes(messages(args.commits) if args.commits else "")
    found = problems(ROOT, closed, closing)
    for p in found:
        print(f"plan: {p}", file=sys.stderr)
    if found:
        return 1
    print(f"plan: {len(pointers(ROOT))} open rows, goals and chores, each on an issue" + (" that is open" if args.issues else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
