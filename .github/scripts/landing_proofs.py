#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Which proofs a change needs, and whether prove-crates.yml has passed them.

No check of a pull request runs these proofs: they take an hour and more. So a change could be green and break one
(MISTAKES: landed-before-its-proof-ran). This owns the answers:

  Tree.needs()   the crates to prove for some changed files:
                 - a file of rattle/compiler or rattle/library that a crate's proof reads: that crate (Tree.owner)
                 - what proofs share, such as rattle/logic, a library of lemmas, the model of x86 and antt itself: one
                   crate that is proved with it stands for all (Tree.shared)
                 - what a crate shows to others, its specs and lemmas: also the crates that name it in their deps, if
                   there are at most MOST_USERS
  Tree.unstated() changed crates whose BUILD.bazel doesn't tell whether they have a theorem. None lands: a crate
                 without one says `proved = False`, and only then nothing is asked for it
  dropped()      crates that had a theorem on the base branch and have none after the merge. One lands only if the
                 "## Soundness" section of the pull request names its folder, so nobody drops a proof unseen
  passed()       the crates that a machine has passed at the pull request's head, or at an earlier head since which nothing
                 that a proof reads has changed but by a clean merge of the base branch. The commits' own diffs say
                 so, never their messages. The run must have used the base branch's own scripts, or a branch could
                 say of itself that it passed. If a run proves library/core and library/std on a machine of their own,
                 its crates of the compiler count only with a proof of those two: they rest on it.
  due()          what prove-main.yml proves at night: the crates for which anything that their proof reads differs on
                 main from the commit they last passed at. It finds what needs() leaves out: the other users of a
                 crate that very many use, and all the crates that one stood for.

trusted_base.py, a required check, asks for the first four. So they hold for every way of merging: land-pr.sh, the merge
bot, and the button on GitHub.

Usage: landing_proofs.py REPO BRANCH BASE_REV HEAD_REV     (exit 0: free to land, 1: not, 2: not readable; the text of the
                                                            pull request in $PR_BODY)
       landing_proofs.py due REPO                          (prints crates=... for GITHUB_OUTPUT; HEAD is main's)
"""
import ast
import datetime as dt
import functools
import json
import os
import re
import subprocess
import sys
from pathlib import Path

import review_hold

ROOT = Path(__file__).resolve().parents[2]
PROVED_FOLDERS = ("antt", "rattle", "x86-model")
# What the antt that checks the proofs is built from, and its libraries that rattle/antt/BUILD.bazel declares.
ANTT = re.compile(r"antt/(Cargo\.lock$|(crates/[^/]+|kernels/([^/]+/)+?)/?(src|prelude|modules)/|lib/|port/(collections|seplogic)/)")
THIRD_PARTY = re.compile(r"third_party/[^/]+/")
# NAME.windows.rt takes the place of NAME.rt for Windows only, and NAME.wasm.rt for WebAssembly. Every proof is about Linux.
OTHER_PLATFORM = re.compile(r"\.\w+\.rt$")
READ = re.compile(r"BUILD\.bazel|(src|specs|lemmas|proofs)/.*\.(rt|rs|antt)")  # by a crate's proof, in its folder
SHOWN = re.compile(r"(specs|lemmas)/.*|proofs/Impls(\.antt|/.*)")  # what the contracts that others read are made of
CRATE_RULES = {"rattle_library", "rattle_binary", "printed_crate"}
LEMMA_RULES = {"antt_library"}
RUST_RULES = {"rust_library"}  # built by rustc, for the antt that checks proofs. It has no theorem of Rattle's
CODE = re.compile(r"src/.*\.(rt|rs)")
STD = "library/std"  # the largest proof with the logic that every crate has
LIBRARY = {"library/core", STD}  # what every crate of the compiler rests on
WITH_ALL_LEMMAS = "compiler/backend/passes/statics/executable"  # its logic is //compiler:logic, the largest
# (the build file, the logic it declares, the crate that is proved with all of its libraries), smallest logic first
LOGICS = (("bazel", "logic", STD), ("bazel", "linux_logic", WITH_ALL_LEMMAS), ("compiler", "logic", WITH_ALL_LEMMAS))
# What builds antt and declares its libraries for the proofs, and the crate that stands for all.
ANTT_BUILDS = {"rattle/antt/BUILD.bazel": STD, "rattle/bazel/antt.BUILD.bazel": STD}
# The lists of the files that a proof reads of the model of x86, and the crate that is proved with them.
MODEL_LOCKS = {"rattle/logic/linux/table/model.lock": STD,
               "rattle/compiler/backend/refinement/model/source/model.lock": WITH_ALL_LEMMAS}
TITLE = re.compile(r"prove (.+) at ([0-9a-f]{40})")  # the run-name of prove-crates.yml
JOB = re.compile(r"(?:.* / )?prove \((.+)\)")  # the name of its jobs, one for each machine
DAYS = 30
MACHINES = 4  # to ask for at once; more would keep other pull requests waiting
LONGEST = 340  # characters of crates in one run: with the commit they name its concurrency group, and GitHub starts no run whose group has over 400
MOST_USERS = 40  # with these a landing waits for up to two hours of proofs, not for a day
NIGHTLY = 8  # groups for the machines of one night. Fewer crates in each keep the name of its job short
IN_A_GROUP = 6


def declared(build):
    """(rule, {argument: its expression}) for each rule that the text of a BUILD.bazel declares."""
    return [(call.func.id, {it.arg: it.value for it in call.keywords})
            for call in ast.walk(ast.parse(build)) if isinstance(call, ast.Call) and isinstance(call.func, ast.Name)]


def value(arguments, name, default=None):
    return getattr(arguments.get(name), "value", default)


def folders(expression):
    """The folders of the labels in a rule's argument. One that begins with a colon has none."""
    return {it.value[2:].split(":")[0] for it in (ast.walk(expression) if expression else ())
            if isinstance(it, ast.Constant) and isinstance(it.value, str) and it.value.startswith("//")}


def ships(folder):
    """Whether crates of this folder in rattle/ are proved. A crate of tests ships nothing."""
    top, *_ = parts = folder.split("/")
    return top in ("compiler", "library") and "tests" not in parts


class Tree:
    """One commit's rattle/ folder. read: a path -> its text, or None. paths: the paths of all files in rattle/."""

    def __init__(self, read, paths):
        self.read, self.paths = functools.cache(read), paths

    def package(self, path):
        """(the folder in rattle/ of the nearest BUILD.bazel, the path from there), or None."""
        inside = THIRD_PARTY.sub("", path.removeprefix("rattle/")).split("/")
        for end in range(len(inside) - 1, 0, -1):
            folder = "/".join(inside[:end])
            if path.startswith("rattle/") and self.read(f"rattle/{folder}/BUILD.bazel") is not None:
                return folder, "/".join(inside[end:])
        return None

    @functools.cache
    def crate(self, folder):
        """The arguments of the crate with proofs that a folder declares, or None."""
        if not ships(folder):
            return None
        return next((arguments for rule, arguments in declared(self.read(f"rattle/{folder}/BUILD.bazel") or "")
                     if rule in CRATE_RULES and value(arguments, "proved") is not False), None)

    def part(self, path):
        """(the folder of the package, the path in there) of a file that the proof of a crate there would read, or None."""
        found = self.package(path)
        return found if found and READ.fullmatch(found[1]) and not OTHER_PLATFORM.search(path) else None

    def owner(self, path):
        """(the crate whose proof reads this file, its path in there), or None."""
        found = self.part(path)
        return found if found and self.crate(found[0]) is not None else None

    def unstated(self, files):
        """The folders of changed crates of which nobody can tell whether they have a theorem."""
        found = []
        for folder in sorted({part[0] for path in files if (part := self.part(path)) and ships(part[0])}):
            top = f"rattle/{folder}/"
            if any(rule in CRATE_RULES | RUST_RULES or value(arguments, "proved") is False
                   for rule, arguments in declared(self.read(f"{top}BUILD.bazel"))):
                continue
            if any(path.startswith(top) and CODE.fullmatch(path.removeprefix(top)) for path in self.paths()):
                found.append(folder)
        return found

    @functools.cached_property
    def lemmas(self):
        """{the folder of a library that proofs import: the crate that stands for all with it}"""
        found = {}
        for folder, name, stands in LOGICS:
            logics = {value(arguments, "name"): arguments for _, arguments in
                      declared(self.read(f"rattle/{folder}/BUILD.bazel") or "") if "libraries" in arguments}
            while name in logics:
                for library in folders(logics[name]["libraries"]):
                    found.setdefault(library, stands)
                name = (value(logics[name], "base") or "").removeprefix(":")
        return found

    @functools.cached_property
    def named(self):
        """{a file that is listed, or that lists what proofs read: the crates that stand for those proved with it}"""
        found = {path: {crate} for path, crate in ANTT_BUILDS.items()}
        for folder, _, crate in LOGICS:
            found.setdefault(f"rattle/{folder}/BUILD.bazel", set()).add(crate)
        for lock, crate in MODEL_LOCKS.items():
            found[lock] = found[lock.replace("model.lock", "BUILD.bazel")] = {crate}
            for line in (self.read(lock) or "").splitlines():
                found.setdefault("x86-model/" + line.partition("  ")[2], set()).add(crate)
        return found

    def shared(self, path):
        """The crates that stand for all whose proof reads this file, which no crate owns."""
        if ANTT.match(path):
            return {STD}
        if path in self.named:
            return self.named[path]
        found = self.package(path)
        if found and READ.fullmatch(found[1]) and found[0] in self.lemmas:
            if any(rule in LEMMA_RULES for rule, _ in declared(self.read(f"rattle/{found[0]}/BUILD.bazel"))):
                return {self.lemmas[found[0]]}
        return set()

    @functools.cached_property
    def crates(self):
        """{each crate with proofs: the crates whose contracts its proof reads}"""
        named = {}
        for path in self.paths():
            folder = path.removeprefix("rattle/").removesuffix("/BUILD.bazel")
            if path.endswith("/BUILD.bazel") and (arguments := self.crate(folder)) is not None:
                core = {"library/core"} if value(arguments, "uses_core") is not False else set()
                named[folder] = (folders(arguments.get("deps")) | core) - {folder}
        found = {}
        for crate, below in named.items():
            # Of the standard library it reads the contracts all the way down.
            below, waiting = set(below), list(below)
            while waiting:
                it = waiting.pop()
                if it.startswith("library/"):
                    waiting += named.get(it, set()) - below
                    below |= named.get(it, set())
            found[crate] = below
        return found

    def users(self, files):
        """The crates whose proof reads a contract that these files change in another crate."""
        shown = {found[0] for path in files if (found := self.owner(path)) and SHOWN.fullmatch(found[1])}
        return {crate for crate, below in self.crates.items() if below & shown} if shown else set()

    def needs(self, files):
        """(the crates to prove for a change of these files, how many more use what it changes and are left out)"""
        own = {found[0] for path in files if (found := self.owner(path))}.union(*map(self.shared, files))
        users = self.users(files) - own
        return (own | users, 0) if len(users) <= MOST_USERS else (own, len(users))

    def why_again(self, crate, files):
        """0 if a file changed that this crate's proof reads and few others do, 1 if one that all share, else None."""
        if crate in self.users(files) or any((found := self.owner(path)) and found[0] == crate for path in files):
            return 0
        return 1 if any(map(self.shared, files)) else None


def dropped(old, new, files, moves):
    """The crates with a theorem in the tree `old` that have none in `new`. files: the paths that differ between them.

    A crate whose files have all gone to crates with a theorem took its proof along. moves(): {a path that only `old`
    has: where git finds that file in `new`, or None}.
    """
    lost = {found[0] for path in files if (found := old.owner(path)) and found[1] == "BUILD.bazel" and new.crate(found[0]) is None}
    where = moves() if lost else {}

    def moved(crate):
        read = [path for path in old.paths() if f"/{crate}/" in path and not path.endswith("/BUILD.bazel")
                and (found := old.owner(path)) and found[0] == crate]
        return bool(read) and all((path := where.get(it, it)) and new.owner(path) for it in read)
    return sorted(crate for crate in lost if not moved(crate))


def is_named(crate, text):
    """Whether a text names the folder of this crate, and not only of one inside it."""
    return re.search(rf"(?<![\w./-])(//|rattle/)?{re.escape(crate)}(?![./]?[\w-])", text) is not None


def runs(repo, workflow, ask, today=None):
    """The runs of a workflow in the last days, also those that have not ended."""
    since = (today or dt.date.today()) - dt.timedelta(days=DAYS)
    return [run for page in ask(f"repos/{repo}/actions/workflows/{workflow}/runs"
                                f"?created=%3E%3D{since}&per_page=100") for run in page["workflow_runs"]]


def by_hand(repo, ours, ask, today=None):
    """(run, commit, crates) for each run of prove-crates.yml. ours: whether a commit's scripts are main's."""
    return [(run, title[2], set(re.split(r"[\s,]+", title[1].strip()))) for run in runs(repo, "prove-crates.yml", ask, today)
            if (title := TITLE.fullmatch(run["display_title"])) and ours(run["head_sha"])]


def by_machine(repo, run, ask):
    """(the crates of each machine of a run that passed, those that wait for a proof of the library, what they wait for).

    A machine passes only with all of its crates, whatever becomes of the others. So nobody waits for the run's last job,
    which gets a machine of its own to list them for people. A run that proves the library on a machine of its own
    doesn't check it beside the compiler's crates, so until that has passed they rest on what nobody checked.
    """
    ended = [(set(name[1].split()), job["conclusion"] == "success")
             for page in ask(f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100") for job in page["jobs"]
             if (name := JOB.fullmatch(job["name"]))]
    green = {crate for crates, is_green in ended if is_green for crate in crates}
    alone = any(crates <= LIBRARY for crates, _ in ended)
    below = LIBRARY & {crate for crates, _ in ended for crate in crates} if alone else set()
    waiting = set() if below <= green else {crate for crate in green if crate.startswith("compiler/")}
    return green - waiting, waiting, below


def passed(repo, asked, heads, ask):
    """The crates that passed at one of these heads. asked: see by_hand."""
    found, unsure = set(), []
    for run, commit, crates in asked:
        if commit in heads:
            # A run may also have proved the library, which its title doesn't name.
            green, waiting, below = by_machine(repo, run, ask)
            found |= green | (crates if run["conclusion"] == "success" else set())
            unsure.append((waiting, below))
    return found.union(*(waiting for waiting, below in unsure if below <= found))


def machines(needed, most=MACHINES):
    """Crates as the input of prove-crates.yml: a comma starts another machine."""
    return ", ".join(" ".join(needed[i::most]) for i in range(min(most, len(needed))))


def inputs(needed, most=MACHINES):
    """The crates as inputs of as many runs of prove-crates.yml as it takes, which share the machines."""
    asked = machines(needed, most)
    if len(asked) <= LONGEST or len(needed) == 1:
        return [asked]
    return [it for half in (needed[::2], needed[1::2]) for it in inputs(half, max(1, most // 2))]


def commands(needed, head, base, repo, is_fork):
    """What starts the proofs of these crates. On main, the workflow takes no commit that only a fork has: what a run
    there caches, all branches read. So such a run gets a branch of its own, at a commit of main."""
    starts = [f'gh workflow run prove-crates.yml -R {repo} -f commit={head} -f crates="{it}"' for it in inputs(needed)]
    if not is_fork:
        return starts
    branch = f"prove-{head[:9]}"
    return [f"gh api repos/{repo}/git/refs -f ref=refs/heads/{branch} -f sha={base}",
            *(f"{start} --ref {branch}" for start in starts),
            f"gh api -X DELETE repos/{repo}/git/refs/heads/{branch}    (when every run has ended)"]


def missing(repo, branch, needed, head, untouched, ours, ask):
    """The crates among those needed that have no run that passed. untouched: see review_hold.same_change."""
    if not needed:
        return []
    asked = by_hand(repo, ours, ask)
    lacking = needed - passed(repo, asked, [head], ask)
    if any(lacking & crates for *_, crates in asked):
        lacking -= passed(repo, asked, review_hold.same_change(repo, head, branch, ask, PROVED_FOLDERS, untouched), ask)
    return sorted(lacking)


def due(tree, proved, changed):
    """The crates to prove tonight, most urgent first. proved: (when, commit, crates) for what passed. changed: a commit
    -> the files that differ now, or None."""
    last = {crate: commit for _, commit, crates in sorted(proved, key=lambda it: it[0]) for crate in crates}
    when = {crate: at for at, _, crates in sorted(proved, key=lambda it: it[0]) for crate in crates}
    found = []
    for crate in tree.crates:
        files = changed(last[crate]) if crate in last else None
        why = 1 if files is None else tree.why_again(crate, files)
        if why is not None:
            found.append((why, when.get(crate, ""), crate))
    return [crate for *_, crate in sorted(found)]


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)


def tree_of(commit):
    def read(path):
        said = git("show", f"{commit}:{path}")
        return said.stdout if said.returncode == 0 else None

    def paths():
        said = git("ls-tree", "-r", "-z", "--name-only", commit, "rattle/")
        said.check_returncode()
        return [path for path in said.stdout.split("\0") if path]
    return Tree(read, paths)


def differ(old, new):
    """The files in which two commits differ, or None if git can't say."""
    said = git("diff", "--name-only", "-z", "--no-renames", old, new)
    return [path for path in said.stdout.split("\0") if path] if said.returncode == 0 else None


def moves(old, new):
    """{each path in rattle/ that only the tree `old` has: where git finds that file in `new`, or None}"""
    said = git("diff", "--name-status", "-z", "--find-renames", "--diff-filter=RD", old, new, "--", "rattle/")
    said.check_returncode()
    words, found = iter(said.stdout.split("\0")[:-1]), {}
    for status in words:
        path = next(words)
        found[path] = next(words) if status.startswith("R") else None
    return found


def from_base(base):
    return lambda commit: git("merge-base", "--is-ancestor", commit, base).returncode == 0


def main(repo, branch, base, head, merged, files, soundness, ask=review_hold.pages):
    """merged: the tree of merging head into base, which changes these files. soundness: the pull request's section."""
    tree = tree_of(head)

    def untouched(parent, commit):
        changed = differ(parent, commit)
        return changed is not None and not tree.needs(changed)[0]

    try:
        unstated = tree.unstated(files)
        unnamed = [crate for crate in dropped(tree_of(base), tree_of(merged), files, lambda: moves(base, merged))
                   if not is_named(crate, soundness)]
        needed, left_out = tree.needs(files)
        lacking = missing(repo, branch, needed, head, untouched, from_base(base), ask)
        is_fork = bool(lacking) and not git("branch", "-r", "--contains", head).stdout.strip()
    except (subprocess.CalledProcessError, SyntaxError, ValueError, KeyError, IndexError, TypeError) as error:
        print(f"::error::The proof runs of {head[:9]} could not be read, so it is not free to land: {error!r}")
        return 2
    if left_out:
        print(f"::notice::{left_out} more crates use the contracts that this changes. That is too many for a landing to "
              "wait for: prove-main.yml proves them at night.")
    for folder in unstated:
        print(f"::error::rattle/{folder} has code, but its BUILD.bazel doesn't tell whether it has a theorem. Please declare "
              "it with rattle_library or rattle_binary. If it has no theorem, write `proved = False` in that rule, and no "
              "proof is asked for it.")
    for crate in unnamed:
        print(f"::error::This drops the proof of {crate}: it has a theorem on the base branch, and none after this change. "
              "If that is meant, please say why in the `## Soundness` section of the pull request's description, and name "
              f"the crate there by its folder, `{crate}`. This check then runs again by itself.")
    if not lacking:
        return 1 if unstated or unnamed else 0
    print(f"::error::This changes what {', '.join(lacking)} proves, and no passed run of prove-crates.yml has it at "
          f"{head[:9]} (CICD.yaml, a-proof-passes-before-the-landing). Thank you for working on proved code! There is "
          "nothing that the author has to do for this: a maintainer starts the proofs, and runs this check again when "
          "they have passed. Only a crate that has no theorem needs no run, and it says so with `proved = False` in its "
          "BUILD.bazel. The commands:" + "".join(f"%0A  {it}" for it in commands(lacking, head, base, repo, is_fork)))
    return 1


def tonight(repo, ask=review_hold.pages):
    """The crates that prove-main.yml proves of HEAD, as the input of prove-crates.yml. Empty: none is due."""
    ours = from_base("HEAD")
    proved = [(run["created_at"], commit, crates) for run, commit, crates in by_hand(repo, ours, ask)
              if run["conclusion"] == "success"]
    proved += [(run["created_at"], run["head_sha"], by_machine(repo, run, ask)[0])
               for run in runs(repo, "prove-main.yml", ask) if ours(run["head_sha"])]
    tree = tree_of("HEAD")
    waiting = due(tree, proved, functools.cache(lambda commit: differ(commit, "HEAD")))
    chosen = waiting[:NIGHTLY * IN_A_GROUP]
    print(f"{len(waiting)} of {len(tree.crates)} crates are due, and tonight has room for {len(chosen)} of them",
          file=sys.stderr)
    return machines(chosen, NIGHTLY)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "due":
        print(f"crates={tonight(sys.argv[2])}")
        sys.exit(0)
    if len(sys.argv) != 5:
        sys.exit(__doc__.strip())
    import trusted_base
    changed_files = trusted_base.changed_files(*sys.argv[3:])
    if changed_files is None:
        sys.exit("landing-proofs: it does not merge cleanly into its base; merge main into it first")
    sys.exit(main(*sys.argv[1:3], *map(trusted_base.commit, sys.argv[3:]), trusted_base.merged_tree(*sys.argv[3:]),
                  changed_files, trusted_base.soundness_text(os.environ.get("PR_BODY", ""))))
