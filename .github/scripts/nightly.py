#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The jobs that run by the clock, at most once a day: a red one is seen, and
one that would repeat a run that passed doesn't run.

Nobody waits for such a job, so a red one stays unseen: on a pull request the
author looks, here nobody does. ci_slots.py report names a workflow that fails
three times a day; one that runs once a day never does.

  watch FILE    run by nightly.yml when the workflow FILE has ended. It keeps
                one issue for FILE: opened when the newest run is red, written
                again while it stays red, closed when it is green. A run that
                was only cancelled says nothing, and changes nothing.
  needed FILE   run by a long daily job before it takes a big machine: prints
                `go=false` when the last run that passed was of this same
                commit, else `go=true`. A red run is always repeated.

It owns those two answers. How an issue is kept, how a workflow file is read
and how GitHub is asked belong to ci_slots.py.

Environment: GH_TOKEN, GH_REPO, DRY_RUN (`true` to only report); needed also
reads GITHUB_SHA.
"""
from __future__ import annotations

import os
import re
import sys

import ci_slots as S

GREEN, RED = "green", "red"
READ = 20  # the newest runs asked for; the issue counts no further back


def by_the_clock(texts: dict[str, str]) -> dict[str, bool]:
    """Workflow file -> whether it runs every day, for each one that its
    schedule starts at a fixed hour, so once a day or less often."""
    out = {}
    for name, text in texts.items():
        if "schedule" not in S.events(text):
            continue
        crons = [c.split() for c in re.findall(r"""^    - cron: ["']([^"']+)["']""", text, re.M)]
        if crons and all(c[0].isdigit() and c[1].isdigit() for c in crons):
            out[name] = any(c[2:] == ["*"] * 3 for c in crons)
    return out


def verdict(run: dict, text: str, jobs_of) -> str | None:
    """GREEN, RED or None for a run that ended without an answer.

    GitHub calls a job that its own time limit ended `cancelled`, as it does
    one that a person stopped; only the minutes tell them apart."""
    said = run.get("conclusion")
    if said == "success":
        return GREEN
    if said in ("failure", "timed_out", "startup_failure"):
        return RED
    if said == "cancelled" and S.ended_by_limit(text, jobs_of(run["id"])):
        return RED
    return None


def red_since(runs: list[dict], text: str, jobs_of) -> tuple[bool, list[dict]]:
    """(whether any run has an answer, the red runs since the last green one).
    runs: newest first."""
    red = []
    for run in runs:
        said = verdict(run, text, jobs_of)
        if said == GREEN:
            return True, red
        if said == RED:
            red.append(run)
    return bool(red), red


def title(name: str) -> str:
    return f"The scheduled job {name.rsplit('.', 1)[0]} is red"


def body(name: str, red: list[dict]) -> str:
    newest, first = red[0], red[-1]
    return "\n".join([
        f"The newest scheduled run of `.github/workflows/{name}` on main failed: {newest['html_url']}", "",
        f"- Its commit: {newest['head_sha'][:9]}",
        f"- Failed runs since the last one that passed: {len(red)}",
        f"- The first of them: {first['html_url']} (commit {first['head_sha'][:9]}, {first['created_at'][:10]})", "",
        "`.github/scripts/nightly.py watch` writes this issue again after each run and closes it when one passes. "
        "Once the cause is fixed, the next scheduled run does that.",
    ])


def scheduled(repo: str, name: str, more: str, api) -> list[dict] | None:
    got = api(f"repos/{repo}/actions/workflows/{name}/runs?event=schedule&branch=main&{more}", check=False)
    return None if got is None else got.get("workflow_runs", [])


def watch(repo: str, name: str, dry_run: bool, api=S.gh) -> int:
    text = (S.WORKFLOWS / name).read_text(encoding="utf-8")

    def jobs_of(run_id):
        return (api(f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100", check=False) or {}).get("jobs", [])

    runs = scheduled(repo, name, f"status=completed&per_page={READ}", api)
    if runs is None:
        S.log(f"{name}: GitHub gave no list of its runs, so its issue stays as it is")
        return 1
    known, red = red_since(runs, text, jobs_of)
    if not known:
        S.log(f"{name}: no scheduled run has an answer yet")
        return 0
    S.log(f"{name}: {f'red, {len(red)} failed run(s)' if red else 'green'}")
    S.keep_issue(repo, title(name), body(name, red) if red else None, dry_run, api, "The newest scheduled run passed.")
    return 0


def needed(repo: str, name: str, commit: str, api=S.gh) -> bool:
    """Whether a scheduled run of this commit can tell anything new. If GitHub
    doesn't answer, it runs."""
    passed = scheduled(repo, name, "status=success&per_page=1", api) or []
    return not (passed and passed[0]["head_sha"] == commit)


def main(argv: list[str]) -> int:
    repo = os.environ.get("GH_REPO", "")
    if len(argv) != 3 or argv[1] not in ("watch", "needed") or not (S.WORKFLOWS / argv[2]).is_file():
        sys.exit(__doc__)
    if not repo:
        sys.exit("GH_REPO is not set")
    if argv[1] == "watch":
        return watch(repo, argv[2], os.environ.get("DRY_RUN") == "true")
    print(f"go={'true' if needed(repo, argv[2], os.environ['GITHUB_SHA']) else 'false'}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
