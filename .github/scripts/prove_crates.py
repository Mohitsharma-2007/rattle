#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Check the proofs of named crates at one commit, for prove-crates.yml.

COMMIT and CRATES come from the environment. CRATES has the crates' folders in
rattle/, such as compiler/cli; a comma starts another machine.

  plan      checks both, and prints groups=JSON for GITHUB_OUTPUT, a machine each
  prove     proves the crates one after another with the compiler at
            rattle/build/rattle, and writes what became of each to a file
  report    compares what was asked for with those files, for the job's summary

A library's proof is its theorem. A program's is its verdict, which also needs the theorems of all the
crates below it. A crate has passed only if a machine says so for this commit, and failed only if a step
of its own proof did. All else is NOT RUN with the reason: no result, no time left, no memory left, no
proofs in it, or an error before its proof was tried. The status of `prove` and of `report` is 0 only
when every crate has passed.

Usage: prove_crates.py plan
       prove_crates.py prove SOURCES DISK_CACHE MINUTES RESULT
       prove_crates.py report FOLDER
"""
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
from collections import deque
from pathlib import Path

PASSED, FAILED, NOT_RUN = "passed", "failed", "NOT RUN"
MOST_MACHINES = 8
MAIN = "refs/heads/main"
# The package that prove() adds to a checkout. It has a theorem_test for the library that is proved.
PACKAGE = "prove-crates"
NO_MEMORY = re.compile(r"\(Killed\)|Exit 137|signal 9|Out of memory|bad_alloc")
ERROR = re.compile(r"(?m)^ERROR: (?:\S*/rattle/)?(.*)")
MEMORY = Path("/proc/meminfo")


def machines(crates):
    """The crates of each machine, in the order they were asked for."""
    groups = [group.split() for group in crates.split(",")]
    named = [crate for group in groups for crate in group]
    if not all(groups):
        raise ValueError("name at least one crate for each machine, such as: compiler/cli compiler/cli/rattle, compiler/typeck")
    for crate in named:
        if not re.fullmatch(r"[a-z][a-z0-9_-]*(/[a-z0-9_-]+)*", crate):
            raise ValueError(f"{crate!r} is not a folder in rattle/, such as compiler/cli")
        if named.count(crate) > 1:
            raise ValueError(f"{crate} is named twice")
    if len(groups) > MOST_MACHINES:
        raise ValueError(f"that is {len(groups)} machines, and one run may take {MOST_MACHINES}")
    return groups


def full_id(commit):
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError(f"{commit!r} is not the full id of a commit")
    return commit


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def plan(commit, crates, ref):
    """The machines as the workflow's matrix."""
    groups = machines(crates)
    if git("cat-file", "-e", f"{full_id(commit)}^{{commit}}").returncode:
        # A commit of a fork's pull request is on no branch here, but GitHub gives it by its id.
        if git("fetch", "-q", "--depth=1", "--filter=blob:none", "origin", commit).returncode:
            raise ValueError(f"this repository has no commit {commit}")
    # What a run on main caches, runs on every branch read. So main runs only code of people who may push here.
    if ref == MAIN and not git("branch", "-r", "--contains", commit).stdout.strip():
        raise ValueError(f"{commit} is on no branch of this repository. Start the workflow on another branch than main for it")
    for crate in (crate for group in groups for crate in group):
        if git("cat-file", "-e", f"{commit}:rattle/{crate}/BUILD.bazel").returncode:
            raise ValueError(f"rattle/{crate} is no crate at {commit}: it has no BUILD.bazel")
    return [{"name": "-".join(group).replace("/", "-")[:80], "crates": " ".join(group)} for group in groups]


def target(crate, kinds):
    """The kind and the label of the one crate with proofs among what `bazel query --output=label_kind` lists of a package.

    A program that calls foreign code is linked from the library NAME.crate. NAME.tests is the crate once more.
    """
    found = []
    for line in kinds.splitlines():
        kind, _, label = line.partition(" rule ")
        name = label.rpartition(":")[2]
        if kind in ("_library", "_binary") and "." not in name.removesuffix(".crate"):
            found.append((kind, label))
    if len(found) != 1:
        raise ValueError(f"rattle/{crate} has {len(found)} crates, and this needs one: {' '.join(label for _, label in found)}")
    return found[0]


def ask(bazel, workspace, crate, *query):
    """What `bazel query` prints about a crate."""
    said = subprocess.run([*bazel, "query", *query], cwd=workspace, capture_output=True, text=True)
    if said.returncode:
        raise ValueError(f"Bazel can't read rattle/{crate}: {said.stderr[-1500:]}")
    return said.stdout


def proved_target(bazel, workspace, crate):
    """The kind and the label of the crate's target. A crate with `proved = False` has no theorem that could pass or fail."""
    kind, label = target(crate, ask(bazel, workspace, crate, "--output=label_kind", f"//{crate}:*"))
    if ask(bazel, workspace, crate, f"attr(proved, 0, {label})").strip():
        raise ValueError("it has no proofs (proved = False)")
    return kind, label


def check(workspace, kind, label):
    """What Bazel has to do for the crate's proof.

    The rule of a program gives no theorem to a theorem_test, but its executable comes only from a verdict. A
    verdict_test would do no more than build that, and can only stand in the program's own package.
    """
    if kind == "_binary":
        return ["build", label]
    package = Path(workspace, PACKAGE)
    package.mkdir(exist_ok=True)
    Path(package, "BUILD.bazel").write_text(
        'load("//tests:defs.bzl", "theorem_test")\n\n'
        f'theorem_test(name = "theorem", size = "small", crate = "{label}")\n')
    return ["test", f"//{PACKAGE}:theorem"]


def outcome(crate, status, log):
    """What Bazel's status and output say of the crate's proof."""
    if status == 0:
        return PASSED, ""
    if NO_MEMORY.search(log):
        return NOT_RUN, "the machine ran out of memory"
    # The words are the progress_message of a proof's steps in rattle/bazel/proofs.bzl.
    if status == 3 or re.search(rf"(?m)^ERROR: .*: Checking the [\w-]+ of //{re.escape(crate)}:\S+ failed: ", log):
        return FAILED, ""
    error = ERROR.search(log)
    return NOT_RUN, "it was not tried: " + (error[1] if error else f"Bazel stopped with status {status}")


def memory_in_use():
    """The megabytes of memory and swap in use on this machine, or 0 where Linux doesn't tell."""
    if not MEMORY.exists():
        return 0
    free = {name: int(rest.split()[0]) for name, _, rest in (line.partition(":") for line in MEMORY.read_text().splitlines())}
    return (free["MemTotal"] - free["MemAvailable"] + free["SwapTotal"] - free["SwapFree"]) // 1024


class Peak(threading.Thread):
    """Reads the machine's memory every second while a `with` runs. `most` is the largest number so far."""

    def __init__(self):
        super().__init__(daemon=True)
        self.most, self.ended = memory_in_use(), threading.Event()

    def run(self):
        while not self.ended.wait(1):
            self.most = max(self.most, memory_in_use())

    def __enter__(self):
        self.start()
        return self

    def __exit__(self, *_):
        self.ended.set()
        self.join()


def run(command, folder, seconds):
    """Prints a command's output as it comes. Gives its status, or None when its time ran out, and its last lines."""
    print("+", " ".join(command), flush=True)
    process = subprocess.Popen(command, cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                               errors="replace")
    late, last = [], deque(maxlen=400)

    def stop(*_):
        late.append(True)
        process.terminate()

    signal.signal(signal.SIGALRM, stop)
    signal.alarm(max(1, round(seconds)))
    for line in process.stdout:
        print(line, end="", flush=True)
        last.append(line)
    status = process.wait()
    signal.alarm(0)
    return None if late else status, "".join(last)


def prove(crates, workspace, bazel, end):
    """{crate: what became of it}, for crates that are proved one after another until the time `end`."""
    results = {}
    for crate in crates:
        begun = time.monotonic()
        state, why, log, most = NOT_RUN, "no time was left", "", 0
        if begun < end:
            try:
                kind, label = proved_target(bazel, workspace, crate)
            except ValueError as error:
                why = str(error)
            else:
                with Peak() as peak:
                    status, log = run([*bazel, *check(workspace, kind, label)], workspace, end - begun)
                state, why = (NOT_RUN, "its time ran out") if status is None else outcome(crate, status, log)
                most = peak.most
        results[crate] = {"state": state, "why": why, "seconds": round(time.monotonic() - begun), "megabytes": most,
                          "log": "" if state == PASSED else log[-6000:]}
        print(f"{crate}: {state} {why}", flush=True)
    return results


def compare(commit, crates, files):
    """What became of each crate that was asked for. `files` are the results of the machines that wrote one."""
    found = {}
    for file in files:
        for crate, result in file["crates"].items():
            if file["commit"] != commit:
                result = {"state": NOT_RUN, "why": f"its result is of commit {file['commit']}"}
            found[crate] = result
    nothing = {"state": NOT_RUN, "why": "no machine gave a result"}
    return {crate: found.get(crate, nothing) for group in machines(crates) for crate in group}


def summary(commit, results):
    out = [f"## Proofs at {commit}", "", "| Crate | Result | Time | The machine's memory at its peak |", "|---|---|---|---|"]
    for crate, result in results.items():
        minutes, seconds = divmod(result.get("seconds", 0), 60)
        why = " ".join(result["why"].split()).replace("|", "\\|")[:300]
        out.append(f"| `{crate}` | {result['state']}{': ' + why if why else ''} | {minutes} min {seconds} s | {result.get('megabytes') or '?'} MB |")
    for crate, result in results.items():
        if result.get("log"):
            out += ["", f"The end of the log of `{crate}`:", "", "````text", result["log"].rstrip(), "````"]
    return "\n".join(out) + "\n"


def main(argv):
    commit, crates = os.environ.get("COMMIT", ""), os.environ.get("CRATES", "")
    try:
        if argv == ["plan"]:
            print("groups=" + json.dumps(plan(commit, crates, os.environ.get("GITHUB_REF", MAIN))))
            return 0
        if argv[:1] == ["prove"] and len(argv) == 5:
            sources, cache, minutes, output = Path(argv[1]).resolve(), argv[2], float(argv[3]), Path(argv[4])
            head = git("-C", str(sources), "rev-parse", "HEAD").stdout.strip()
            Path(sources, "rattle/user.bazelrc").write_text(
                f"build --disk_cache={cache}\ncommon --curses=no --show_progress_rate_limit=60\n")
            results = prove(crates.split(), sources / "rattle", ["bazel"], time.monotonic() + minutes * 60)
            output.write_text(json.dumps({"commit": head, "crates": results}))
        elif argv[:1] == ["report"] and len(argv) == 2:
            files = [json.loads(path.read_text()) for path in sorted(Path(argv[1]).glob("**/*.json"))]
            results = compare(commit, crates, files)
            text = summary(commit, results)
            print(text)
            if os.environ.get("GITHUB_STEP_SUMMARY"):
                with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
                    out.write(text)
        else:
            sys.exit(__doc__.strip())
    except ValueError as error:
        print(f"::error::{error}".replace("\n", "%0A"), file=sys.stderr)
        return 1
    return 0 if all(it["state"] == PASSED for it in results.values()) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
