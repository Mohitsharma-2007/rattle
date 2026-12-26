#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""What compiler a run of bootstrap.yml holds, and the run that built the one of a commit from source.

A run holds the compiler of its commit in an artifact, whose name says how it was made
(MADE). A run may also have passed and hold none, or GitHub has deleted it since.

last-compiler.yml asks for the run that built a commit from source, and
outside_projects.py for two compilers to compare.

A commit may need a newer compiler than the last one, for instance when library/core
names a lang item that the last one doesn't know. Then only a build from source gives
its compiler: `gh workflow run bootstrap.yml --ref BRANCH`.

Such a run counts if all of it passed, for exactly this commit, and if it is a run of
this repository's own branch. A pull request of a fork can put any file under the
same name.

COMMIT and GITHUB_REPOSITORY come from the environment.

Usage: source_build.py    prints run=ID for GITHUB_OUTPUT, or run= if there is none
"""
import json
import os
import re
import subprocess
import sys

STARTS = ("schedule", "workflow_dispatch")
# How a run made its compiler, and the name of the artifact that has it. What is built from source
# comes first: a run that has both is known by that one.
MADE = {"from source": "rattle-{commit}", "by last-compiler.yml": "compiler"}


def gh(path):
    return json.loads(subprocess.run(["gh", "api", path], check=True, stdout=subprocess.PIPE, text=True).stdout)


def held(repo, run, api=gh):
    """The compilers that a run still holds: how each was made, and the name of its artifact."""
    found = api(f"repos/{repo}/actions/runs/{run['id']}/artifacts?per_page=100")
    there = {it["name"] for it in found["artifacts"] if not it["expired"]}
    names = {how: name.format(commit=run["head_sha"]) for how, name in MADE.items()}
    return {how: name for how, name in names.items() if name in there}


def source_build(repo, commit, api=gh):
    """The id of the newest run that counts and still has its compiler, or None."""
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError(f"{commit!r} is not the full id of a commit")
    runs = api(f"repos/{repo}/actions/workflows/bootstrap.yml/runs?head_sha={commit}&status=success&per_page=100")
    for run in runs["workflow_runs"]:
        own = (run["head_repository"] or {}).get("full_name") == repo
        if not own or run["event"] not in STARTS or run["conclusion"] != "success" or run["head_sha"] != commit:
            continue
        if "from source" in held(repo, run, api):
            return run["id"]
    return None


if __name__ == "__main__":
    if len(sys.argv) > 1:
        sys.exit(__doc__.strip())
    print(f"run={source_build(os.environ['GITHUB_REPOSITORY'], os.environ['COMMIT']) or ''}")
