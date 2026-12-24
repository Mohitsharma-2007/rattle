#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Choose the two bootstrap runs for the release's outside-project test.

The packaged compiler can come from a run on the tag itself. Its run ID and
digest are fixed by release.yml. The other side is a source build of an older
commit whose compiler is still there and is not the same file. The newest build
on main goes first. A build on another branch counts if main has its commit, so a
missing one can be made: main itself only builds its tip. A tag's build doesn't.
"""
import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path


def gh(path):
    return json.loads(subprocess.check_output(["gh", "api", path]))


def pages(api, url, field):
    page = 1
    while True:
        rows = api(f"{url}per_page=100&page={page}")[field]
        yield from rows
        if len(rows) < 100:
            return
        page += 1


def baseline(repo, run, api):
    """Identify an older commit's source upload before downloading it by ID."""
    number, commit = run["id"], run["head_sha"]
    url = f"repos/{repo}/actions/runs/{number}"
    name = "rattle-" + commit
    assets = [a for a in pages(api, f"{url}/artifacts?name={name}&", "artifacts") if a["name"] == name]
    if not assets or all(a["expired"] for a in assets):
        return None
    if len(assets) != 1:
        raise ValueError(f"run {number} has more than one {name}")
    jobs = [j for j in pages(api, f"{url}/attempts/1/jobs?", "jobs") if j["conclusion"] == "success"]
    source = [j for j in jobs if j["name"] == "stages 2 to 5"]
    cached = any(j["name"] in ("with the last compiler", "with the last compiler / compiler") for j in jobs)
    if cached and not source:
        return None
    if cached or len(source) != 1:
        raise ValueError(f"expected one source job in run {number}")
    asset = assets[0]
    digest = re.fullmatch(r"sha256:([0-9a-f]{64})", asset.get("digest") or "")
    if not digest:
        raise ValueError(f"missing or invalid digest for {name}")
    records = [s for s in source[0]["steps"] if s["name"].startswith("Compiler artifact ")]
    if records:
        expected = f"Compiler artifact {asset['id']} {digest[1]}"
        valid = len(records) == 1 and records[0]["conclusion"] == "success" and records[0]["name"] == expected
    else:
        # Allow a historical baseline only if its workflow did not record
        # uploads yet. Never give that exception to the packaged compiler.
        workflow = api(f"repos/{repo}/contents/.github/workflows/bootstrap.yml?ref={commit}")
        text = base64.b64decode(workflow["content"])
        uploads = [s for s in source[0]["steps"] if s["conclusion"] == "success"
                   and s["name"].startswith("Run actions/upload-artifact@")]
        valid = (b"Stages 2 to 5" in text and b"Compiler artifact " not in text and len(uploads) == 1
                 and uploads[0]["started_at"] <= asset["created_at"] <= uploads[0]["completed_at"])
    if not valid:
        raise ValueError(f"missing or mismatched build record for {name} in run {number}")
    return {"run": number, "commit": commit, "artifact": asset["id"], "sha256": digest[1]}


def pair(repo, number, commit, api=gh, differs=lambda last: True):
    if not re.fullmatch(r"[1-9][0-9]*", number) or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("the package must name its bootstrap run and commit")
    actions = f"repos/{repo}/actions"

    def eligible(run):
        return (run["path"].partition("@")[0] == ".github/workflows/bootstrap.yml"
                and run["event"] in ("schedule", "workflow_dispatch")
                and (run["head_repository"] or {}).get("full_name") == repo
                and run["conclusion"] == "success" and run["run_attempt"] == 1)

    new = api(f"{actions}/runs/{number}")
    if not eligible(new) or str(new["id"]) != number or new["head_sha"] != commit:
        raise ValueError(f"run {number} is not the successful first bootstrap attempt at {commit}")

    candidates = []
    for event in ("schedule", "workflow_dispatch"):
        url = f"{actions}/workflows/bootstrap.yml/runs?event={event}&status=success&"
        candidates.extend(run for run in pages(api, url, "workflow_runs")
                          if eligible(run) and run["head_sha"] != commit
                          # The build of a tag whose release was held would hide the same fault in the next tag.
                          and not re.match(r"v[0-9]", run["head_branch"] or ""))

    def order(run):
        return run["head_branch"] == "main", run["created_at"], run["id"]

    for run in sorted(candidates, key=order, reverse=True):
        # A build that started earlier can be of a newer commit than the tag.
        # Asked this way round, the answer has no diff.
        if api(f"repos/{repo}/compare/{commit}...{run['head_sha']}?per_page=1")["status"] != "behind":
            continue
        try:
            last = baseline(repo, run, api)
        except ValueError as error:
            if run["head_branch"] == "main":
                raise
            print(f"passed over run {run['id']} on another branch: {error}", file=sys.stderr)
            continue
        if last and differs(last):
            return {"last": last, "new": {"run": new["id"], "commit": commit, "artifact": "rattle-" + commit}}
    raise ValueError("no source build of an older commit still has a compiler that differs from this one. "
                     "Start bootstrap.yml with from=source on a branch at an older commit of main "
                     "whose compiler has other sources. When it has passed on its first attempt, re-run the failed jobs")


def unpack(archive, expected, binary):
    digest = hashlib.sha256()
    with archive.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != expected:
        raise ValueError("the earlier compiler zip does not match its SHA-256")
    with zipfile.ZipFile(archive) as z:
        if z.namelist() != ["rattle"]:
            raise ValueError("the earlier compiler zip must contain just rattle")
        binary.parent.mkdir(parents=True, exist_ok=True)
        with z.open("rattle") as src, binary.open("xb") as dst:
            shutil.copyfileobj(src, dst)


def prepare(repo, number, commit, packaged):
    binary = Path("compilers/last/rattle")

    def differs(last):
        """Fetch it. Compared with itself, a compiler shows nothing."""
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "compiler.zip"
            path = f"repos/{repo}/actions/artifacts/{last['artifact']}/zip"
            with archive.open("wb") as f:
                subprocess.run(["gh", "api", path], stdout=f, check=True)
            unpack(archive, last["sha256"], binary)
        if hashlib.sha256(binary.read_bytes()).hexdigest() != packaged:
            return True
        binary.unlink()
        return False

    return pair(repo, number, commit, differs=differs)


if __name__ == "__main__":
    try:
        print(json.dumps(prepare(os.environ["GH_REPO"], os.environ["NEW"], os.environ["GITHUB_SHA"],
                                 os.environ["COMPILER_SHA256"])))
    except ValueError as error:
        sys.exit(f"::error::{error}")
    except subprocess.CalledProcessError as error:
        sys.exit(f"::error::{' '.join(error.cmd)} failed (gh's own words are in the log); re-run the failed jobs")
