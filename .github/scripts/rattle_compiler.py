#!/usr/bin/env python3
"""The Rattle compiler that a runner builds and tests with: which one, for which system, and how it gets there.

Every workflow and script that needs a Rattle compiler it did not build itself asks here, and
.github/rattle-compiler.json is the one place that names it:

  pin         the commit of main whose compiler is used, and the day GitHub stops keeping it. The compiler is the
              one that bootstrap.yml built from source there, twice, to the same bytes. It is named, and not "the
              newest", so that a new compiler comes in with a pull request of its own: only that pull request
              can be broken by it. bootstrap.yml opens that pull request after each of its builds on main
              (`offer`), so the pin moves long before GitHub drops the old compiler, and nobody has to remember.
  built_twice the job of that workflow which shows that two builds from source gave the same bytes. A run
              where it did not pass gives no compiler to pin.
  compilers   one row for each system that a compiler of that commit runs on: the name of its artifact and
              the SHA-256 of the artifact's zip. A system with no row has no Rattle compiler, and fetch says so
              and stops. Nothing here ever starts rustc in its place.
  targets     one row for each system that stack/ is built and tested for with Rattle. `required` rows are
              the parts of the job that every merge waits for (antt.yml takes them from `matrix`); a `waiting`
              row runs nothing and says in `waits_for` what it waits for. A row is added here, never as a
              copied job.
  merges_wait_for   the runners a required row may ask for.
  other_ways  the workflows that still take a compiler from the cache themselves, each with what it waits for.
              The list is exact both ways, so a new one is refused and one that is gone leaves its row.

Usage: rattle_compiler.py fetch NEW_FOLDER   the pinned compiler for this machine and its standard library,
                                             as NEW_FOLDER/package (needs git, and gh with a login)
       rattle_compiler.py matrix             the required rows, as an output of a workflow step
       rattle_compiler.py check              the file keeps its own rules
       rattle_compiler.py record TARGET      how many commits of main in a row passed that row's part of the job
       rattle_compiler.py pin RUN            move the pin to the compilers of that run of bootstrap.yml on main
       rattle_compiler.py offer RUN          the same, as the pull request `compiler-pin` (bootstrap.yml does this)
"""
import copy
import datetime
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FILE = ROOT / ".github/rattle-compiler.json"
STATES = ("waiting", "required")
# A step that takes the compiler from the cache by itself. A line that begins with a dash is the next step's.
OWN_WAY = re.compile(r"uses: actions/cache[^\n]*\n(?:(?! *- ) [^\n]*\n)*? +path: rattle/build/rattle\n")
WARN_DAYS = 21  # three weekly builds from source can still replace the pin
BRANCH = "compiler-pin"
JOB = "stack library tests, built with Rattle ({name})"  # as antt.yml names a part of the job
AUTHOR = ["-c", "user.name=github-actions[bot]", "-c", "user.email=41898282+github-actions[bot]@users.noreply.github.com"]


class Refused(Exception):
    """Why no compiler was fetched."""


def load(path=FILE):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def own_ways(workflows, maker):
    """The workflows, as {path: text}, that take a compiler from the cache themselves. The one that builds it may."""
    return sorted(path for path, text in workflows.items() if path != maker and OWN_WAY.search(text))


def tree_workflows(root=ROOT):
    return {str(path.relative_to(root)): path.read_text(encoding="utf-8") for path in sorted((root / ".github/workflows").glob("*.yml"))}


def problems(data, workflows):
    """What in the file breaks its rules, as sentences. `workflows` is {path: text}."""
    out = []
    found, listed = own_ways(workflows, data.get("workflow")), data.get("other_ways", {})
    for path in found:
        if path not in listed:
            out.append(f"{path} takes a compiler from the cache by itself: get it with `rattle_compiler.py fetch`")
    for path, why in listed.items():
        if path not in found:
            out.append(f"other_ways: {path} no longer takes a compiler by itself, so its row goes")
        elif not why:
            out.append(f"other_ways: {path} does not say what it waits for")
    pin = data.get("pin", {})
    if not re.fullmatch(r"[0-9a-f]{40}", pin.get("commit", "")):
        out.append("pin: `commit` is not a full commit id")
    try:
        datetime.date.fromisoformat(pin.get("expires", ""))
    except ValueError:
        out.append("pin: `expires` is not a day, as in 2027-01-22")
    compilers = data.get("compilers", [])
    for row in compilers:
        if not re.fullmatch(r"[0-9a-f]{64}", row.get("sha256", "")):
            out.append(f"compiler {row.get('name')}: `sha256` is not a SHA-256 sum")
        if "{commit}" not in row.get("artifact", ""):
            out.append(f"compiler {row.get('name')}: `artifact` does not name the commit, so an old compiler would pass for a new one")
        if not row.get("system") or not row.get("machine"):
            out.append(f"compiler {row.get('name')}: it needs `system` and `machine`")
    for what, keys in (("compiler", [row.get("name") for row in compilers]),
                       ("system", [(row.get("system"), row.get("machine")) for row in compilers]),
                       ("target", [row.get("name") for row in data.get("targets", [])])):
        for key in sorted({key for key in keys if keys.count(key) > 1}, key=str):
            out.append(f"{what} {key} is there twice")
    names = {row.get("name") for row in compilers}
    for row in data.get("targets", []):
        name, state = row.get("name"), row.get("state")
        if state not in STATES:
            out.append(f"target {name}: `state` is {state!r}, not one of {', '.join(STATES)}")
        elif state == "waiting":
            if not row.get("waits_for"):
                out.append(f"target {name}: a waiting row says in `waits_for` what it waits for")
        else:
            if row.get("waits_for"):
                out.append(f"target {name}: a required row waits for nothing")
            if row.get("compiler") not in names:
                out.append(f"target {name}: a required row names its compiler, and {row.get('compiler')!r} is none of them")
            if row.get("runner") not in data.get("merges_wait_for", []):
                out.append(f"target {name}: no merge waits for the runner {row.get('runner')!r} (`merges_wait_for`)")
        if not row.get("runner"):
            out.append(f"target {name}: it needs `runner`")
    if not required(data):
        out.append("no target is required, so nothing would build stack/ with Rattle before a merge")
    return out


def required(data):
    """The rows that every merge waits for, as the parts of one job."""
    return [{"name": row["name"], "runner": row["runner"]} for row in data.get("targets", []) if row.get("state") == "required"]


def compiler_for(data, system, machine):
    """The row of the compiler that runs on this system. With none there is no fallback."""
    for row in data["compilers"]:
        if (row["system"], row["machine"]) == (system, machine):
            return row
    have = ", ".join(f"{row['system']} {row['machine']}" for row in data["compilers"])
    raise Refused(f"there is no Rattle compiler for {system} {machine} yet (there is one for: {have}). "
                  "Nothing is built with rustc instead: add the system to .github/rattle-compiler.json once bootstrap.yml builds its compiler.")


def choose(artifacts, name):
    """The id of the artifact to trust among GitHub's answers. Anyone's pull request can upload one of any name, so
    only a run on main of this very repository counts."""
    for it in artifacts:
        run = it.get("workflow_run") or {}
        if (it.get("name") == name and not it.get("expired") and run.get("head_branch") == "main"
                and run.get("head_repository_id") is not None and run.get("head_repository_id") == run.get("repository_id")):
            return it["id"]
    raise Refused(f"GitHub has no artifact {name} from a run on main (it keeps one until the pin's `expires`). "
                  "Take the pull request `compiler-pin`, or run `rattle_compiler.py pin` on a newer run of bootstrap.yml.")


def days_left(data, today):
    return (datetime.date.fromisoformat(data["pin"]["expires"]) - today).days


def verified(path, sha256):
    """The file is exactly the bytes that the file names."""
    found = hashlib.sha256(Path(path).read_bytes()).hexdigest()
    if found != sha256:
        raise Refused(f"the downloaded compiler has the SHA-256 sum {found}, and .github/rattle-compiler.json names {sha256}")


def gh(*args, out=None):
    """Runs gh; the answer as text, or into the file `out`."""
    try:
        if out is None:
            return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
        with open(out, "wb") as to:
            subprocess.run(["gh", *args], check=True, stdout=to)
    except FileNotFoundError:
        raise Refused("gh is not installed") from None
    except subprocess.CalledProcessError as error:
        raise Refused(f"gh {' '.join(args)} failed: {(error.stderr or '').strip() or error.returncode} (GitHub gives artifacts only to a login)") from None
    return None


def fetch(data, folder, system, machine, today, ask=gh, run=subprocess.run):
    """Puts the pinned compiler for this system into the new `folder`, and its standard library beside it."""
    row = compiler_for(data, system, machine)
    repo, commit = data["repository"], data["pin"]["commit"]
    name = row["artifact"].format(commit=commit)
    left = days_left(data, today)
    if left < WARN_DAYS:
        print(f"::warning::GitHub keeps the pinned Rattle compiler for {left} more days. Take the pull request `compiler-pin`, which bootstrap.yml opens after each build on main.")
    found = json.loads(ask("api", f"repos/{repo}/actions/artifacts?name={name}&per_page=100"))
    artifact = choose(found.get("artifacts", []), name)
    folder = Path(folder)
    (folder / "download").mkdir(parents=True)
    packed = folder / "download/rattle.zip"
    ask("api", f"repos/{repo}/actions/artifacts/{artifact}/zip", out=packed)
    verified(packed, row["sha256"])
    with zipfile.ZipFile(packed) as it:
        compiler = Path(it.extract("rattle", folder / "download"))
    compiler.chmod(0o755)
    # The library's sources, of the same commit: a compiler and a library of two commits need not fit.
    sources = folder / "sources"
    for command in (["git", "init", "-q", str(sources)],
                    ["git", "-C", str(sources), "fetch", "-q", "--depth", "1", "--filter=blob:none", f"https://github.com/{repo}.git", commit],
                    ["git", "-C", str(sources), "sparse-checkout", "set", "rattle/library"],
                    ["git", "-C", str(sources), "-c", "advice.detachedHead=false", "checkout", "-q", "FETCH_HEAD"],
                    [str(ROOT / "stack/rattle-std.sh"), str(compiler), str(sources / "rattle"), str(folder / "package")]):
        run(command, check=True)
    return folder / "package"


def pinned(data, run, jobs, artifacts):
    """The file with its pin moved to the compilers of one run, as GitHub describes the run, its jobs and its artifacts.
    Only a run on main of this repository counts, of the workflow that builds from source, and only when its two
    builds gave the same bytes. Every system keeps a compiler: a run that lacks one moves nothing."""
    here, there = (run.get("repository") or {}).get("id"), (run.get("head_repository") or {}).get("id")
    if run.get("path") != data["workflow"] or run.get("head_branch") != "main" or here is None or here != there:
        raise Refused(f"only a run of {data['workflow']} on main of this repository gives a compiler to pin")
    if [job.get("conclusion") for job in jobs if job.get("name") == data["built_twice"]] != ["success"]:
        raise Refused(f"the run does not show that two builds from source gave the same bytes (its job `{data['built_twice']}`)")
    new, commit, days = copy.deepcopy(data), run["head_sha"], []
    for row in new["compilers"]:
        name = row["artifact"].format(commit=commit)
        found = [it for it in artifacts if it.get("name") == name and not it.get("expired")
                 and re.fullmatch(r"sha256:[0-9a-f]{64}", it.get("digest") or "")]
        if len(found) != 1:
            raise Refused(f"the run has {len(found)} artifacts {name} with a SHA-256 sum, not one; a new pin never drops a system")
        row["sha256"] = found[0]["digest"].split(":")[1]
        days.append(found[0]["expires_at"][:10])
    new["pin"] = {"commit": commit, "expires": min(days)}
    return new


def of_run(data, run_id, ask, run):
    """The file as `pinned` moves it for the run of that number. The pin only moves forward on main."""
    at = f"repos/{data['repository']}/actions/runs/{int(run_id)}"
    new = pinned(data, json.loads(ask("api", at)), json.loads(ask("api", f"{at}/jobs?per_page=100"))["jobs"],
                 json.loads(ask("api", f"{at}/artifacts?per_page=100"))["artifacts"])
    old, commit = data["pin"]["commit"], new["pin"]["commit"]
    if old != commit and run(["git", "merge-base", "--is-ancestor", old, commit]).returncode != 0:
        raise Refused(f"{commit} does not come after the pinned {old} on main (or this clone lacks the history)")
    return new


def body(new, run_id):
    """The description of the pull request that moves the pin."""
    commit, repo = new["pin"]["commit"], new["repository"]
    return (f"The runners build and test `stack/` with the Rattle compiler that `{new['workflow']}` built from source at {commit}, "
            f"in [this run](https://github.com/{repo}/actions/runs/{int(run_id)}). GitHub keeps it until {new['pin']['expires']}.\n\n"
            "The tests of this pull request ran with the new compiler. If a test that `stack/rattle.sh` lists as failing "
            "now passes, the job says so: take its row out here, so that no other pull request meets it.\n\n"
            "## Soundness\n\n"
            "Two builds from source on main gave this compiler, byte for byte, and `rattle_compiler.py fetch` takes only the bytes "
            "whose SHA-256 sum this file names. Nothing is proved with it: the stack is built `--unproved`.\n")


def offer(data, run_id, path=FILE, ask=gh, run=subprocess.run):
    """Moves the pin as the pull request BRANCH, and starts its tests. Returns what it did, as a sentence."""
    new = of_run(data, run_id, ask, run)
    if new == data:
        return f"{data['pin']['commit']} is the pin already"
    Path(path).write_text(json.dumps(new, indent=2) + "\n", encoding="utf-8")
    title = f"Build and test with the Rattle compiler of {new['pin']['commit'][:10]}"
    for command in (["git", "checkout", "-q", "-B", BRANCH],
                    ["git", *AUTHOR, "commit", "-q", "-m", title, "--", str(path)],
                    ["git", "push", "-q", "--force", "origin", BRANCH]):
        run(command, check=True)
    # A pull request that a workflow opens starts no workflow, so its tests are started here.
    ask("workflow", "run", "antt.yml", "--ref", BRANCH)
    if json.loads(ask("pr", "list", "--head", BRANCH, "--state", "open", "--json", "number")):
        ask("pr", "edit", BRANCH, "--title", title, "--body", body(new, run_id))
    else:
        ask("pr", "create", "--base", "main", "--head", BRANCH, "--title", title, "--body", body(new, run_id))
    number = json.loads(ask("pr", "view", BRANCH, "--json", "number"))["number"]
    ask("workflow", "run", "trusted-base.yml", "--ref", BRANCH, "-f", f"pr={number}")
    return f"pull request {number} moves the pin to {new['pin']['commit']}"


def green_commits(conclusions):
    """How many of the newest commits of main passed in a row: `conclusions` is what the job came to on each finished
    run, newest first. A run where the job did not run (stack/ untouched, or the run replaced) neither counts nor ends
    the row; a failure ends it."""
    count = 0
    for conclusion in conclusions:
        if conclusion == "success":
            count += 1
        elif conclusion in ("failure", "timed_out"):
            break
    return count


def record(data, target, enough, ask=gh):
    """green_commits of one row's part, as GitHub has it. Stops asking once `enough` commits are counted."""
    if target not in [row["name"] for row in required(data)]:
        return 0  # a row that no merge waits for has no record
    repo, found = data["repository"], []
    runs = json.loads(ask("api", f"repos/{repo}/actions/workflows/antt.yml/runs?branch=main&event=push&status=completed&per_page=100"))
    for run in runs["workflow_runs"]:
        jobs = json.loads(ask("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100"))["jobs"]
        found += [job.get("conclusion") for job in jobs if job.get("name") == JOB.format(name=target)]
        if found[-1:] in (["failure"], ["timed_out"]) or green_commits(found) >= enough:
            break
    return green_commits(found)


def main(argv):
    data = load()
    if len(argv) == 2 and argv[0] == "record":
        print(f"{record(data, argv[1], 10**6)} commits of main in a row passed `{JOB.format(name=argv[1])}`")
        return 0
    if len(argv) == 2 and argv[0] in ("pin", "offer"):
        try:
            if argv[0] == "offer":
                print("rattle_compiler.py: " + offer(data, argv[1]))
            else:
                FILE.write_text(json.dumps(of_run(data, argv[1], gh, subprocess.run), indent=2) + "\n", encoding="utf-8")
        except Refused as why:
            print(f"::error::rattle_compiler.py: {why}", file=sys.stderr)
            return 1
        return 0
    if argv == ["check"]:
        found = problems(data, tree_workflows())
        for line in found:
            print(f"rattle-compiler.json: {line}", file=sys.stderr)
        return 1 if found else 0
    if argv == ["matrix"]:
        print("stack_rattle=" + json.dumps(required(data), separators=(",", ":")))
        return 0
    if len(argv) == 2 and argv[0] == "fetch":
        if os.path.lexists(argv[1]):
            sys.exit("rattle_compiler.py: the folder is there already; name a new one")
        try:
            package = fetch(data, Path(argv[1]).absolute(), platform.system(), platform.machine(), datetime.date.today())
        except Refused as why:
            print(f"::error::rattle_compiler.py: {why}", file=sys.stderr)
            return 1
        print(f"rattle_compiler.py: now run stack/rattle.sh {package}")
        return 0
    sys.exit(__doc__.split("Usage: ", 1)[1].rstrip())


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
