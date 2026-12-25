#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Build public projects that use Rattle with the last compiler and with the new one, and say what changed.

.github/workflows/outside-projects.yml runs this before a release (#1592). The projects are in
.github/outside-projects.json, each with

    name        what the result calls it
    repository  where it is, a public https address on GitHub
    commit      the full id of the commit that is built; nothing newer is ever fetched
    rattle      where the project expects the module (the folder rattle/ of this repository), from its own folder
    minutes     how long all its steps may take with one compiler
    steps       the words after "bazel", from the cheapest to the dearest; the first that fails ends the run

Each project is

    same     it came equally far with both compilers. It may fail with both: then the result says where.
    better   it came further with the new compiler
    worse    it came less far with the new compiler, and the release has to wait
    not run  with one of the compilers nothing is known, and the result says why

A project that is worse holds the release until somebody has looked: until "looked_at" has a line for it,
{"name": ..., "commit": the project's, "new": the commit of the new compiler, "because": what was found}. The
line counts for that compiler and that commit of the project only. They are read from main's list, and all else from the checkout.

The code of a project is not ours. Its commands run as a user of their own, who may not use sudo, and get
an environment with nothing in it but the names in ENVIRONMENT.

Usage: outside_projects.py check                  the list is well formed
       outside_projects.py matrix                 the names, as a JSON list
       outside_projects.py pick [NEW [LAST]]      the two runs of bootstrap.yml that hold the compilers
       outside_projects.py run NAME SIDE COMMIT COMPILER OUT
                                                  one project with one compiler (a Linux runner only)
       outside_projects.py say FOLDER NEW LIST    the table, from the files that "run" wrote; LIST has "looked_at"
"""
import hashlib
import json
import os
import re
import secrets
import shutil
import subprocess
import sys
import time
from pathlib import Path, PurePosixPath

import source_build

LIST = Path(__file__).resolve().parents[1] / "outside-projects.json"
OURS = "https://github.com/openrattleorg/rattle"
SHA = re.compile(r"[0-9a-f]{40}")
REVIEW = {"name", "commit", "new", "because"}
NAME = re.compile(r"[a-z0-9][a-z0-9-]{0,40}")
REPOSITORY = re.compile(r"https://github\.com/[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9][A-Za-z0-9._-]*")
WORD = re.compile(r"--[a-z_]+(?:=[a-z0-9_]+)?|//[A-Za-z0-9_./:-]*")
FIELDS = {"name", "repository", "commit", "rattle", "minutes", "steps"}
SIDES = ("last", "new")
# The longest that the job in outside-projects.yml leaves for the steps.
MOST_MINUTES = 150

USER = "outside"
WORK = Path("/srv/outside")
ENVIRONMENT = {"HOME": f"/home/{USER}", "USER": USER, "LANG": "C.UTF-8"}
# A free runner has 4 processors and 16 GB.
BAZEL = ["--color=no", "--curses=no", "--jobs=3", "--local_resources=memory=HOST_RAM*.75"]
STOPPED = (124, 137)  # "timeout" ended the command


# ---------- the list ----------

def module_folder(project):
    """The folder where the module goes, from the folder that holds the project, or None if it is outside that."""
    parts = [project["name"]]
    for part in PurePosixPath(project["rattle"]).parts:
        if part == "/":
            return None
        if part != "..":
            parts.append(part)
        elif not parts:
            return None
        else:
            parts.pop()
    return "/".join(parts) if parts and parts != [project["name"]] else None


def problems(data):
    """What is wrong with the list."""
    out, names = [], set()
    for project in data.get("projects") or []:
        name = project.get("name", "?")
        if set(project) != FIELDS:
            out.append(f"{name}: the fields must be {', '.join(sorted(FIELDS))}")
            continue
        if not NAME.fullmatch(name):
            out.append(f"{name}: a name has small letters, digits and hyphens")
        if name in names:
            out.append(f"{name}: is there twice")
        names.add(name)
        if not REPOSITORY.fullmatch(project["repository"]):
            out.append(f"{name}: the repository must be an https address of a project on GitHub")
        if not SHA.fullmatch(project["commit"]):
            out.append(f"{name}: the commit must be a full id of 40 digits, not a branch or a tag")
        if module_folder(project) is None:
            out.append(f"{name}: the module must be in the project's folder or beside it")
        if not (isinstance(project["minutes"], int) and 0 < project["minutes"] <= MOST_MINUTES):
            out.append(f"{name}: the minutes must be from 1 to {MOST_MINUTES}")
        steps = project["steps"]
        if not steps:
            out.append(f"{name}: has no steps")
        for step in steps:
            if step[:1] not in (["build"], ["test"]) or not all(WORD.fullmatch(word) for word in step[1:]) \
                    or not any(word.startswith("//") for word in step[1:]):
                out.append(f"{name}: a step is build or test, plain options and at least one label, not {step}")
    if not names:
        out.append("there are no projects")
    for line in data.get("looked_at") or []:
        if set(line) != REVIEW or not str(line.get("because", "")).strip():
            out.append(f"looked_at: each line has a name, commit, new and because, not {line}")
        elif line["name"] not in names:
            out.append(f"looked_at: {line['name']} is not a project of the list")
        elif not all(SHA.fullmatch(line[key]) for key in ("commit", "new")):
            out.append(f"looked_at: {line['name']}: commit and new must each be the full id of a commit")
    return out


def load(path=LIST):
    data = json.loads(path.read_text(encoding="utf-8"))
    found = problems(data)
    if found:
        sys.exit("\n".join(f"{path.name}: {line}" for line in found))
    return data


def reviews(path):
    """The lines of another commit's list that say who looked. Its other fields may have changed since."""
    lines = json.loads(path.read_text(encoding="utf-8")).get("looked_at") or []
    return [line for line in lines if set(line) == REVIEW and str(line["because"]).strip()]


# ---------- the two compilers ----------

def pick(runs, holds, new="", last=""):
    """The runs of bootstrap.yml whose compilers are compared: those that are named by their number, or else the
    newest good one on main that holds a compiler, and the newest such run before it of another commit.

    holds(run) gives the compilers that a run still has (source_build.held). One of last-compiler.yml is
    compared like one from source: both are the compiler of their commit, and bootstrap.yml fails when the two
    ways give different bytes."""
    # The branch of a fork's pull request may be called main as well.
    good = [run for run in runs if run["conclusion"] == "success" and run["head_branch"] == "main"
            and run["event"] in ("push", *source_build.STARTS)
            and run["path"].split("@")[0] == ".github/workflows/bootstrap.yml"]
    good.sort(key=lambda run: run["created_at"], reverse=True)

    def described(run):
        for how, artifact in holds(run).items():
            return {"run": run["id"], "commit": run["head_sha"], "made": how, "artifact": artifact}
        return None

    def named(number):
        for run in good:
            if str(run["id"]) == number:
                found = described(run)
                if found:
                    return run, found
                raise ValueError(f"run {number} holds no compiler: it left none, or GitHub has deleted it since")
        raise ValueError(f"{number} is not a run of bootstrap.yml that passed on main")

    def newest(wanted):
        return next(((run, found) for run in good if wanted(run) and (found := described(run))), (None, None))

    newer, new_one = named(new) if new else newest(lambda run: True)
    if newer is None:
        raise ValueError("no run of bootstrap.yml that passed on main holds a compiler; start bootstrap.yml")
    older, last_one = named(last) if last else newest(
        lambda run: run["created_at"] < newer["created_at"] and run["head_sha"] != newer["head_sha"])
    if older is None:
        raise ValueError("no earlier run holds the compiler of another commit to compare with")
    if older["head_sha"] == newer["head_sha"]:
        raise ValueError("both runs built the same commit, so there is nothing to compare")
    return {"last": last_one, "new": new_one}


def compilers_text(picked):
    """What the summary says about the two compilers."""
    return "\n".join(["## The two compilers", "", *(
        f"- {side}: commit {picked[side]['commit']}, made {picked[side]['made']} in run {picked[side]['run']}" for side in SIDES), ""])


# ---------- one project with one compiler ----------

class Runner:
    """The machine. The tests have one that only writes down what it is asked."""

    def own(self, *words):
        """A command of ours, as the user of the job."""
        subprocess.run(words, check=True)

    def theirs(self, words, folder, seconds):
        """A command that may run the project's code. Returns its exit status."""
        bazel = shutil.which("bazel") or shutil.which("bazelisk")
        path = ":".join(([str(Path(bazel).parent)] if bazel else []) + ["/usr/local/bin", "/usr/bin", "/bin"])
        given = [f"{name}={value}" for name, value in {**ENVIRONMENT, "PATH": path}.items()]
        command = ["sudo", "-n", "-u", USER, "env", "-i", f"--chdir={folder}", *given,
                   "timeout", "--kill-after=30", str(max(1, int(seconds))), *words]
        # What the project prints must not be read as a command to the runner.
        token = secrets.token_hex(16)
        print(f"::stop-commands::{token}", flush=True)
        try:
            return subprocess.run(command, stdin=subprocess.DEVNULL).returncode
        finally:
            print(f"\n::{token}::", flush=True)

    def clock(self):
        return time.monotonic()


def prepare(machine, project, commit, compiler):
    """The project at its commit, and the module of our commit with its compiler where the project looks for it."""
    machine.own("sudo", "useradd", "--create-home", USER)
    # Where the runner keeps its own files.
    machine.own("chmod", "o-rwx", os.path.expanduser("~"))
    machine.own("sudo", "install", "-d", "-o", USER, "-g", USER, str(WORK))
    for folder, repository, wanted in (("ours", OURS, commit), (project["name"], project["repository"], project["commit"])):
        there = WORK / folder
        for words in (["git", "init", "-q", str(there)],
                      ["git", "-C", str(there), "fetch", "-q", "--depth=1", repository, wanted],
                      ["git", "-C", str(there), "checkout", "-q", "--detach", wanted]):
            if machine.theirs(words, WORK, 600) != 0:
                return f"{repository} at {wanted[:12]} could not be fetched"
    machine.own("sudo", "install", "-D", "-o", USER, "-g", USER, "-m", "755", compiler, str(WORK / "ours/rattle/build/rattle"))
    link = WORK / module_folder(project)
    if machine.theirs(["mkdir", "-p", str(link.parent)], WORK, 60) != 0 \
            or machine.theirs(["ln", "-s", "-T", str(WORK / "ours/rattle"), str(link)], WORK, 60) != 0:
        return f"something is at {project['rattle']} already"
    return None


def build(machine, project):
    """How many steps passed, and what ended the run."""
    end = machine.clock() + project["minutes"] * 60
    for number, step in enumerate(project["steps"]):
        left = end - machine.clock()
        if left < 1:
            return number, "slow"
        status = machine.theirs(["bazel", step[0], *BAZEL, *step[1:]], WORK / project["name"], left)
        if status:
            return number, "slow" if status in STOPPED else "failed"
    return len(project["steps"]), "passed"


def run(machine, project, side, commit, compiler):
    result = {"name": project["name"], "side": side, "commit": project["commit"], "compiler": commit,
              "sha256": hashlib.sha256(Path(compiler).read_bytes()).hexdigest()}
    problem = prepare(machine, project, commit, compiler)
    if problem:
        return {**result, "passed": 0, "end": "not run", "why": problem}
    passed, end = build(machine, project)
    return {**result, "passed": passed, "end": end, "why": ""}


# ---------- the result ----------

def compare(last, new):
    """same, better, worse or not run."""
    if last is None or new is None or "not run" in (last["end"], new["end"]):
        return "not run"
    if last["passed"] == new["passed"]:
        # Both ran out of time before anything was built.
        return "not run" if last["passed"] == 0 and last["end"] == new["end"] == "slow" else "same"
    return "better" if new["passed"] > last["passed"] else "worse"


def how_far(project, result):
    if result is None:
        return "the job ended with no result"
    if result["end"] == "not run":
        return result["why"]
    if result["end"] == "passed":
        return "passed"
    step = " ".join(["bazel", *project["steps"][result["passed"]]])
    return ("out of time in " if result["end"] == "slow" else "failed in ") + f"`{step}`"


def say(data, results, new):
    """The text of the summary, and whether the release may go on."""
    found = {(r["name"], r["side"]): r for r in results}
    looked = {(line["name"], line["commit"]): line["because"] for line in data["looked_at"] if line["new"] == new}
    rows, held, ran = [], [], False
    for project in data["projects"]:
        name = project["name"]
        last, now = (found.get((name, side)) for side in SIDES)
        # A result of another commit of the project, or of another compiler, says nothing here.
        last = last if last and last["commit"] == project["commit"] else None
        now = now if now and now["commit"] == project["commit"] and now["compiler"] == new else None
        word = compare(last, now)
        ran = ran or word != "not run"
        if word == "worse":
            if (name, project["commit"]) in looked:
                word = f"worse, looked at: {looked[name, project['commit']]}"
            else:
                held.append(f"{name} at {project['commit']}")
        rows.append(f"| {name} | {word} | {how_far(project, last)} | {how_far(project, now)} |")
    lines = ["## Outside projects", "", "| Project | New against last | Last compiler | New compiler |", "| --- | --- | --- | --- |", *rows, ""]
    if held:
        lines.append(f"**The release waits.** Worse with the new compiler: {', '.join(held)}. If it may go on, "
                     f"`looked_at` in `.github/outside-projects.json` on `main` gets a line with that commit of the project and `new` "
                     f"{new} that says why, and then the failed jobs are re-run. If the compiler has to be fixed, start again at the fixed commit: a re-run "
                     f"keeps this compiler. If a project's log shows a failed download or lost memory, re-run the job of that "
                     f"project within two days, while this run still has both compilers.")
    elif not ran:
        lines.append("**The release waits.** No project ran with both compilers, so this says nothing about the new one. "
                     "Start the release again on the same tag.")
    else:
        lines.append("No project is worse with the new compiler, or somebody has looked at each that is. "
                     "A project that was not run says nothing.")
    return "\n".join(lines) + "\n", ran and not held


def summary(text):
    """Puts the text on the page of the run, on GitHub."""
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as page:
            page.write(text)


def main(argv):
    command, rest = (argv or [""])[0], argv[1:]
    if command == "check" and not rest:
        print(f"{len(load()['projects'])} outside projects, each at a pinned commit.")
    elif command == "matrix" and not rest:
        print(json.dumps([project["name"] for project in load()["projects"]]))
    elif command == "pick" and len(rest) <= 2:
        repo = os.environ["GH_REPO"]
        runs = source_build.gh(f"repos/{repo}/actions/workflows/bootstrap.yml/runs?branch=main&status=success&per_page=100")
        try:
            picked = pick(runs["workflow_runs"], lambda run: source_build.held(repo, run), *rest)
        except ValueError as problem:
            sys.exit(f"::error::{problem}")
        summary(compilers_text(picked))
        print(json.dumps(picked))
    elif command == "run" and len(rest) == 5:
        name, side, commit, compiler, out = rest
        project = next((it for it in load()["projects"] if it["name"] == name), None)
        if project is None or side not in SIDES or not SHA.fullmatch(commit):
            sys.exit("no such project, side or commit")
        result = run(Runner(), project, side, commit, compiler)
        Path(out).write_text(json.dumps(result), encoding="utf-8")
        print(f"{name} with the {side} compiler: {how_far(project, result)}")
    elif command == "say" and len(rest) == 3:
        results = [json.loads(path.read_text(encoding="utf-8")) for path in sorted(Path(rest[0]).rglob("*.json"))]
        text, may_go_on = say({**load(), "looked_at": reviews(Path(rest[2]))}, results, rest[1])
        print(text)
        summary(text)
        if not may_go_on:
            sys.exit("::error::the outside projects hold the release (see the job's summary)")
    else:
        sys.exit(__doc__[__doc__.index("Usage:"):].strip())


if __name__ == "__main__":
    main(sys.argv[1:])
