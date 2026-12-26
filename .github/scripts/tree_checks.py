#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The quick checks of the whole tree: the one list of them, and the one way to run them.

    tree_checks.py [--base REV] [--upstream REV] [--all]
        Runs every check on this checkout, says each failure, and exits 1 when one failed.
    tree_checks.py --merge BASE HEAD [--upstream REV]
        Runs them on the commit that merging HEAD into BASE would make, in a folder of its own.

A check belongs here when it reads the files of the tree, needs no network and
takes seconds. Four callers share the list: the `repo` job of antt.yml,
tools/check.py, the merge bot (automerge_bot.py) and tools/maintainer/land-pr.sh.
Each used to keep its own, and two changes that were green apart made main red
together (MISTAKES.yaml green-apart-red-together). Unit tests, planted bugs and
anything that builds stay out: they are steps of their own.

--base REV      what a change is compared with; without it, or when git doesn't
                know REV, the checks that can compare read only the tree
--upstream REV  a commit of upstream's main; without it FORK-CHANGES.yaml is not checked
--all           a check that can't run here fails instead of being called NOT RUN

Standard library only; Python 3.9 or newer.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ".github/scripts"
# All the code that the scripts of SCRIPTS load; the other files are data to them (test_tree_checks.py watches them run).
CODE = (SCRIPTS, "docs/templates/project-yaml/check_project_yaml.py")
PY = (sys.executable, "-B")
AT_ONCE = 4   # programs side by side; each stays under 200 MB


class Check(NamedTuple):
    name: str
    cmd: tuple
    with_base: tuple = ()    # added to cmd when there is a commit to compare with
    warns: bool = False      # one generated file: stale, it is regenerated after the merge and holds nothing


def script(name, *args):
    return (*PY, f"{SCRIPTS}/{name}", *args)


CHECKS = (
    Check("workflow files (actionlint)", ("actionlint",)),
    Check("paths Windows can check out", script("windows_paths.py")),
    Check("no build output or huge file is tracked", script("tracked_binaries.py")),  # MISTAKES.yaml build-output-committed
    Check("test ports", script("free_ports.py")),
    Check("tight clocks and shared folders in tests", script("flaky_tests.py")),
    Check("reference copy of the compiler's types", ("bash", "rattle/reference/mounts/generate.sh", "--check")),
    Check("names in Rattle's build files", script("rattle_refs.py")),
    Check("the Windows model's functions", (*PY, "win-model/win-user/docs/check_lists.py")),
    Check("the standard library's Windows twins",
          (*PY, "rattle/tests/unproved/std_windows/twins/check.py", "rattle/library/std/src")),
    Check("CODEOWNERS matches MAINTAINERS", script("codeowners.py", "--check")),
    Check("unsafe code has an owner", script("unsafe_owners.py")),
    Check("names follow Rust", script("naming.py", "--check")),
    Check("workflow time limits", script("workflow_limits.py", "--check")),
    Check("CI budget", script("ci_slots.py", "check")),
    Check("the Rattle compiler of the runners", script("rattle_compiler.py", "check")),
    Check("project YAML templates", script("project_yaml.py", "--check")),
    Check("root YAML documents", script("root_yaml.py")),
    Check("page assets", script("site_assets.py", "--check")),
    Check("page FAQ", script("site_faq.py")),
    Check("support grid", script("support_matrix.py", "--check")),
    Check("shipped skills", script("skill_models.py")),
    Check("functionality checklist", script("functionality_checklist.py", "--check"), ("--base", "{base}")),
    # Reads the pull request's text from PR_BODY, when there is one.
    Check("one plan", script("plan.py", "--check"), ("--commits", "{base}..HEAD")),
    Check("Markdown links", script("md_links.py")),
    Check("FORK-CHANGES.yaml", script("fork_changes.py", "{upstream}")),
    Check("floor documents", script("floor_docs.py")),
    Check("MISTAKES.yaml", script("mistakes.py"), ("--commits", "{base}..HEAD")),
    Check("language of each source file", script("source_language.py"), ("--base", "{base}")),
    # Asks GitHub one thing, and only for a change that takes rustc out of the stack's build.
    Check("calls of rustc and cargo", script("rustc_uses.py"), ("--base", "{base}")),
    Check("REDTEST-CHECKLIST.yaml", script("redtest_checklist.py", "--check"), warns=True),
)


def command(check, base, upstream):
    """The words of the check's command line."""
    words = check.cmd + (check.with_base if base else ())
    return [w.replace("{base}", base or "").replace("{upstream}", upstream or "") for w in words]


def new_enough_bash():
    if not shutil.which("bash"):
        return False
    said = subprocess.run(["bash", "--version"], capture_output=True, text=True).stdout
    version = re.search(r"version (\d+)\.(\d+)", said)
    return bool(version) and (int(version[1]), int(version[2])) >= (4, 4)


def missing(check, upstream):
    """Why the check can't run on this machine, or None."""
    if check.cmd[0] == "actionlint" and not shutil.which("actionlint"):
        return "actionlint is not installed (github.com/rhysd/actionlint)"
    if check.cmd[0] == "bash" and not new_enough_bash():
        return f"{check.cmd[1]} needs bash 4.4 (on macOS: brew install bash)"
    if f"{SCRIPTS}/unsafe_owners.py" in check.cmd and sys.version_info < (3, 11):
        return "unsafe_owners.py needs Python 3.11, whose standard library reads TOML"
    if "{upstream}" in check.cmd and not upstream:
        return "upstream's main is not here to compare with"
    return None


def run(checks, root, base=None, upstream=None, everything=False, say=print):
    """Runs the checks in root and says how each ended; the names of those that failed."""
    def one(check):
        began, why = time.monotonic(), missing(check, upstream)
        if why:
            return check, None, why, 0.0
        done = subprocess.run(command(check, base, upstream), cwd=root, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, text=True, errors="replace")
        return check, done.returncode, done.stdout.strip(), time.monotonic() - began

    failed = []
    with ThreadPoolExecutor(AT_ONCE) as pool:
        for check, code, said, took in pool.map(one, checks):
            if code == 0:
                say(f"ok       {check.name} ({took:.1f} s)")
            elif code is None and not everything:
                say(f"NOT RUN  {check.name}: {said}")
            elif check.warns:
                say(f"::warning::{check.name} is stale; land-pr.sh or the bot's checklist PR regenerates it")
            else:
                failed.append(check.name)
                say(f"FAILED   {check.name}\n{said}")
    return failed


def git(*args, cwd=ROOT, env=None):
    return subprocess.run(["git", *args], cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout.strip()


def on_merge(base, head, root=ROOT, reviewed=False, upstream=None):
    """Runs the checks on what merging head into base makes: (whether they passed, what they said).

    reviewed: a maintainer read head, so its own list and scripts run, compared with base as in its
    own checks. Otherwise the CODE of base runs on the merged tree as data, and nothing of head does.
    Raises CalledProcessError when the two conflict, or when head leaves no place for that CODE.
    """
    with tempfile.TemporaryDirectory(prefix="merged-tree-") as tmp:
        index, folder = Path(tmp, "index"), Path(tmp, "tree")
        env = {**os.environ, "GIT_INDEX_FILE": str(index)}
        base, head = git("rev-parse", f"{base}^{{commit}}", cwd=root), git("rev-parse", f"{head}^{{commit}}", cwd=root)
        tree = git("merge-tree", "--write-tree", "--name-only", "--no-messages", base, head, cwd=root).split()[0]
        git("read-tree", tree, cwd=root, env=env)
        if not reviewed:
            # In the index and not in the folder: git refuses a path below a symbolic link that head made.
            git("rm", "-r", "--force", "--quiet", "--cached", "--ignore-unmatch", "--", *CODE, cwd=root, env=env)
            for entry in git("ls-tree", "-r", base, "--", *CODE, cwd=root).splitlines():
                about, path = entry.split("\t")
                mode, _, blob = about.split()
                git("update-index", "--add", "--cacheinfo", mode, blob, path, cwd=root, env=env)
        git("checkout-index", "--all", f"--prefix={folder}/", cwd=root, env=env)
        # The checks list the tracked files and read the history, so the folder is a repository
        # with that index, whose HEAD is the merge and whose objects are root's.
        merge = git("-c", "user.name=tree_checks", "-c", "user.email=tree_checks@localhost",
                    "commit-tree", tree, "-p", base, "-p", head, "-m", "The merge that is checked", cwd=root)
        git("init", "--quiet", str(folder), cwd=root)
        objects = (Path(root) / git("rev-parse", "--git-path", "objects", cwd=root)).resolve()
        (folder / ".git/objects/info/alternates").write_text(f"{objects}\n", encoding="utf-8")
        git("update-ref", "HEAD", merge, cwd=folder)
        shutil.copy2(index, folder / ".git/index")
        cmd = [*PY, f"{SCRIPTS}/{Path(__file__).name}"]
        if reviewed:
            cmd += ["--base", base] + (["--upstream", git("rev-parse", upstream, cwd=root)] if upstream else [])
        else:
            cmd += ["--scripts-only"]
        clean = {k: v for k, v in os.environ.items() if not k.endswith("TOKEN")}
        done = subprocess.run(cmd, cwd=folder, env=clean, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        return done.returncode == 0, done.stdout.strip()


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--base", default="")
    ap.add_argument("--upstream", default="")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--merge", nargs=2, metavar=("BASE", "HEAD"))
    # on_merge()'s: only the checks that are scripts of `SCRIPTS`, which it took from the base.
    ap.add_argument("--scripts-only", action="store_true", help=argparse.SUPPRESS)
    args = ap.parse_args(argv)
    if args.merge:
        try:
            passed, said = on_merge(*args.merge, reviewed=True, upstream=args.upstream)
        except subprocess.CalledProcessError as e:
            passed, said = False, f"tree_checks: {' '.join(args.merge)} can't be merged: {(e.stdout + e.stderr).strip()}"
        print(said)
        return 0 if passed else 1
    known = args.base and subprocess.run(["git", "cat-file", "-e", f"{args.base}^{{commit}}"], cwd=ROOT,
                                         capture_output=True).returncode == 0
    checks = [c for c in CHECKS if not args.scripts_only or any(w.startswith(f"{SCRIPTS}/") for w in c.cmd)]
    failed = run(checks, ROOT, args.base if known else None, args.upstream, args.all)
    print(f"tree_checks: {len(failed)} of {len(checks)} failed: {', '.join(failed)}" if failed
          else f"tree_checks: {len(checks)} checks, none failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
