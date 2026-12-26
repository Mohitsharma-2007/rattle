#!/usr/bin/env python3
"""The auto-merge gate: may this pull request merge with no maintainer?

judge() is a pure function. It takes what the bot read about a PR (its
metadata, its files as git sees them, the checks on its head, and the state
of main) and returns ("auto", []) or ("hold", [reason codes]). Anything it
cannot read or does not understand is a hold. A hold is never a rejection:
the PR waits for a maintainer, who lands it with tools/maintainer/land-pr.sh.

The gate cannot prove that code is not malicious, and does not try to. What
keeps an unreviewed merge safe is what it can never touch: every path with an
owner in .github/CODEOWNERS (the trusted base, .github/, tools/, the site and
the root files) is held here, and GitHub's own branch protection refuses the
bot's merge of an owned path even if this file were wrong.

A core maintainer's approval of the exact head answers the reasons that ask a
person to look (BY_APPROVAL), so an approved PR merges by itself once its
checks pass. It answers nothing that a machine found: a red or missing check,
an objection, an open conversation, hidden characters or a missing proof run
hold the PR whoever approved it.

collect() reads a PR's files from git as data (never from the API's file
list, which truncates) and never runs anything from the PR.

Usage: automerge_gate.py --explain   (print every reason code and its words)
"""
import collections
import fnmatch
import re
import subprocess
import sys
import unicodedata
from pathlib import Path

import review_hold
import trusted_base
from red_runs import ADVISORY, PASSING, had_a_machine

ROOT = Path(__file__).resolve().parents[2]
OWNER_ALONE = "@" + review_hold.OWNER

# Plain words for each reason, as the bot's comment says them.
REASONS = {
    "off": "auto-merge is switched off",
    "main-red": "the last gate on main failed, so nothing merges until it is green",
    "state": "the PR is a draft, closed, not based on main, or does not merge cleanly",
    "objection": "it carries the `hold` label or a review asks for changes",
    "threads": "a review conversation is still open: resolve it, or a maintainer will",
    "author": "the author is blocked or is a bot",
    "identity": "a commit is authored by someone other than the PR's author",
    "owned": "it touches a path with an owner in .github/CODEOWNERS (the trusted base, CI, tools, site or a root file)",
    "mode": "it adds, removes or changes the mode of a symlink, submodule or executable file",
    "build-file": "it changes a build, dependency or toolchain file",
    "size": "it is larger than the auto-merge size limits",
    "binary": "a file is not plain UTF-8 text with Unix line ends",
    "invisible": "it adds invisible or direction-changing characters",
    "non-ascii": "it adds a letter that looks like a Latin one (Cyrillic, Greek, fullwidth) to code",
    "opaque": "it adds a very long line of code or a long encoded blob",
    "path": "a file name is unusual (non-ASCII, a leading dash, a .git part, or a case clash)",
    "link": "it links to a web host the tree does not already link to",
    "list": "it removes or rewrites an entry of a shared list (MISTAKES.yaml, NAMING.yaml), which may be what guards a rule",
    "unproved": "it changes proved Rattle code, and the bot can't see a proof run of this commit: a maintainer lands it after that run",
    "axiom": "it adds an axiom, an unproved escape or a `sorry`",
    "unsafe": "it adds or removes a line of Rust with `unsafe` in it, a symbol's name, or a file taken in as code",
    "ci": "its checks have not all finished and passed yet",
    "untested": "it changes antt code, and ci-ok does not run its tests: the full landing gate must pass first",
    "too-new": "its latest commit is newer than the waiting period",
    "rate": "the daily auto-merge limit is reached",
    "generated": "the bot's own checklist PR does not match a fresh regeneration",
    "unreadable": "the bot could not read the change",
    "moved": "the PR's head moved while the bot was reading it",
    "merged-tree": "merged with today's main it breaks a check of the whole tree, such as a link to a file that has moved",
}

# Reasons that clear up on their own: the bot does not comment about them.
TRANSIENT = {"off", "main-red", "ci", "too-new", "rate", "state", "moved"}

# What an approval answers: each of these asks a person to look, and one has.
# The rest are facts that no approval changes, so a reason added above holds
# everyone until it is listed here on purpose.
BY_APPROVAL = {"owned", "mode", "build-file", "size", "binary", "opaque", "path", "link", "list", "axiom", "unsafe",
               "identity", "rate"}

REQUIRED_CHECKS = ("ci-ok", "trusted-base")

BUILD_NAMES = {
    "Cargo.toml", "Cargo.lock", "build.rs", "BUILD", "BUILD.bazel", ".bazelrc", ".bazelversion",
    "package.json", "package-lock.json", "lake-manifest.json", "lean-toolchain",
    "antt-project.json", "Makefile", "GNUmakefile", "pyproject.toml", "setup.py", "setup.cfg",
    "conftest.py", "Containerfile", "Dockerfile", "go.mod", "go.sum",
}
BUILD_GLOBS = ("rust-toolchain*", "*.bzl", "MODULE.bazel*", "WORKSPACE*", "REPO.bazel",
               "lakefile.*", "*.mk", "requirements*.txt", "Dockerfile.*", "Containerfile.*")
BUILD_DIRS = {".cargo"}

# The bot's own checklist PR.
RECONCILE_BRANCH = "bot/redtest-checklist"
RECONCILE_FILE = "REDTEST-CHECKLIST.yaml"
# Regenerated after every merge, so a contributor's copy never stays.
GENERATED = {RECONCILE_FILE}
# Lists that anyone may add to. An entry that goes away may have been the guard
# of a rule, so `list` holds a removed or changed line.
SHARED_LISTS = {"MISTAKES.yaml", "NAMING.yaml"}

LINK = re.compile(r"https?://([A-Za-z0-9.-]+)")
# Names that RFC 2606 and RFC 6761 keep for examples and tests: nobody can own one.
EXAMPLE_HOST = re.compile(r"(?:.+\.)?(?:example\.(?:com|net|org)|example|test|invalid|localhost)|127\.0\.0\.1")
OPAQUE = re.compile(r"[A-Za-z0-9+/=_-]{120,}")
# A folder or file name of a long path: words, perhaps with a number at the end. An encoded blob has digits all through it.
PATH_PART = re.compile(r"[A-Za-z_-]{0,40}\d{0,4}")
AXIOM = re.compile(r"^\s*(pub\s+)?axiom\b|\"axioms\"|--unproved|\bsorry\b")
# A crate that forbids unsafe code still takes the unsafe code that a macro of
# another crate expands to, so a person reads every such line of Rust, also in
# a comment, and also a removed one (a crate that no longer forbids it). A file
# taken in by `include!` or `#[path]` is Rust whatever its name says.
UNSAFE = re.compile(r"\bunsafe(_code)?\b|\b(no_mangle|export_name|link_section)\b|\binclude\s*!|\bpath\s*=(?!=)")
MAX_LINE = 500


# ---------- policy and CODEOWNERS ----------

def load_policy(text):
    """Read .github/automerge.yaml: `key: int | true | false | [ints]` lines."""
    out = {}
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        key, sep, val = line.partition(":")
        key, val = key.strip(), val.strip()
        if not sep or not re.fullmatch(r"[a-z_]+", key):
            raise ValueError(f"automerge.yaml line {n}: not `key: value`")
        if val in ("true", "false"):
            out[key] = val == "true"
        elif re.fullmatch(r"\d+", val):
            out[key] = int(val)
        elif re.fullmatch(r"\[\s*(\d+\s*(,\s*\d+\s*)*)?\]", val):
            out[key] = [int(x) for x in re.findall(r"\d+", val)]
        else:
            raise ValueError(f"automerge.yaml line {n}: {val!r} is not an int, bool or [ints]")
    need = {"enabled", "blocked_ids", "fixup_author_ids", "max_files", "max_changed_lines",
            "max_commits", "max_file_bytes", "min_age_minutes", "author_merges_per_day",
            "repo_merges_per_day", "merges_per_run", "first_time_ci_per_author_per_day",
            "first_time_ci_per_day"}
    missing = need - out.keys()
    if missing:
        raise ValueError(f"automerge.yaml lacks {sorted(missing)}")
    return out


def owner_rules(text):
    """CODEOWNERS as (pattern, owners) pairs, in file order."""
    rules = []
    for raw in text.splitlines():
        parts = raw.split("#", 1)[0].split()
        if parts:
            rules.append((parts[0], tuple(parts[1:])))
    return rules


def _matches(path, pat):
    if pat == "*":
        return True
    if pat.startswith("**/"):
        part = pat[3:]
        if part.endswith("/"):
            return ("/" + path).find("/" + part) >= 0
        return path == part or path.endswith("/" + part)
    if pat.endswith("/"):
        return path.startswith(pat[1:])
    if pat.startswith("/"):
        return path == pat[1:]
    return False  # a form trusted_base.py refuses; never matches, so never clears an owner


def owners(path, rules):
    """GitHub's rule: the last matching line decides; a line with no owner clears it."""
    found = (OWNER_ALONE,)  # fail closed: a path no line matches is treated as the owner's
    for pat, names in rules:
        if _matches(path, pat):
            found = names
    return found


def owned(path, rules):
    return bool(owners(path, rules))


def owner_alone(path, rules):
    """True when only the owner may let a change of path through: owned, but not by the core team."""
    names = owners(path, rules)
    return bool(names) and trusted_base.CORE_TEAM not in names


# ---------- reading a PR from git ----------

def _git(args, cwd=ROOT, text=False):
    return subprocess.run(["git", "-c", "core.quotePath=false", *args], cwd=cwd, check=True,
                          capture_output=True, text=text).stdout


def says_something(run, repo):
    """A push or dispatched run of main in this repo that was not cancelled.

    The bot starts main's gates by workflow_dispatch after it merges, so a
    dispatched run is as much main's verdict as a push run.
    """
    return (run.get("event") in ("push", "workflow_dispatch") and run.get("head_branch") == "main"
            and (run.get("head_repository") or {}).get("full_name") == repo
            and run.get("conclusion") not in ("cancelled", "skipped"))


def main_runs(page_of, repo, pages=5):
    """Finished runs of main, newest first, read until one says something.

    page_of(n) is page n of the finished runs. Pushes to main share one
    group, so a push that is still waiting when the next one comes ends
    cancelled; on a busy day one page can hold nothing else, and stopping
    there would call main red though a finished run lies on the next page.
    """
    runs = []
    for n in range(1, pages + 1):
        got = page_of(n)
        runs += got
        if not got or any(says_something(r, repo) for r in got):
            break
    return runs


# How many runs of main the bot reads the jobs of to find one with a verdict.
VERDICT_READS = 6


def verdict(jobs):
    """`green`, `red`, or None when a run's jobs say nothing about the code.

    ci-ok fails when a job it needs failed and also when one was cancelled.
    Those are two different things. A job that failed, or that got a machine
    and was then cut off by its own time limit, is a verdict on the code:
    red. A job cancelled before any machine took it (GitHub had no macOS
    runner for an hour on 21 Dec 2026) is no verdict at all: the code was
    never run. Advisory jobs never count, as in checks_reasons().
    """
    gate = [j for j in jobs if j.get("name") == "ci-ok"]
    if not gate:
        return None
    if gate[0].get("conclusion") == "success":
        return "green"
    no_machine = False
    for j in jobs:
        if j.get("name") == "ci-ok" or j.get("name") in ADVISORY:
            continue
        if j.get("conclusion") in ("failure", "timed_out"):
            return "red"
        if j.get("conclusion") == "cancelled":
            if had_a_machine(j):
                return "red"
            no_machine = True
    # ci-ok failed and no job explains it: red, never a guess of green.
    return None if no_machine else "red"


def main_verdict(runs, repo, jobs_of):
    """(`green` or `red`, commit) of the newest run of main in this repo with a verdict, or (None, None).

    The one answer to "did main pass?": the merge bot asks it through
    main_red(), and a push to main is judged from that commit
    (ci_queue.py passed_base()).

    runs: finished workflow runs newest first; jobs_of(run_id) lists a run's
    jobs. A cancelled run says nothing, and neither does one that failed only
    because a machine never came (verdict()): the run before it decides, and
    ci_slots.py pump starts another run on main. A real failure is red until
    a later run passes.
    """
    reads = 0
    for run in runs:
        if not says_something(run, repo):
            continue
        if reads == VERDICT_READS:
            break
        reads += 1
        jobs = jobs_of(run["id"])
        if not any(j.get("name") == "ci-ok" for j in jobs):
            return ("green" if run.get("conclusion") == "success" else "red"), run.get("head_sha")
        said = verdict(jobs)
        if said is not None:
            return said, run.get("head_sha")
    return None, None


def main_red(runs, repo, jobs_of):
    """True unless main_verdict() is green: with no verdict the bot pauses rather than guess."""
    return main_verdict(runs, repo, jobs_of)[0] != "green"


def merge_result(base, head, cwd=ROOT):
    """The tree that merging head into base would make. Raises on a conflict.

    A three-dot diff reads from one merge base; with two (a criss-cross
    history) git picks one and can hide files the real merge changes, such as
    a revert of a trusted file. The merged tree has no such blind spot.
    """
    return _git(["merge-tree", "--write-tree", "--no-messages", base, head], cwd).split()[0].decode("ascii")


# The lists tools/maintainer/land-pr.sh merges by itself when they conflict
# (test_land_pr.py holds the two in step).
SELF_MERGING = ("FORK-CHANGES.yaml", "MISTAKES.yaml", "REDTEST-CHECKLIST.yaml")
PLAIN_PATH = re.compile(r"[A-Za-z0-9][A-Za-z0-9._/+-]*\Z")
CONFLICTS_SHOWN = 10


def conflicts(base, head, cwd=ROOT):
    """The files in which merging head into base conflicts, sorted; [] when it
    merges cleanly. Raises when git cannot answer."""
    done = subprocess.run(["git", "-c", "core.quotePath=false", "merge-tree", "--write-tree", "--name-only",
                           "--no-messages", "-z", base, head], cwd=cwd, capture_output=True)
    if done.returncode == 0:
        return []
    # On a conflict git exits 1 and prints the tree's name, then each file that
    # conflicts. It also exits 1, printing nothing, for a commit it cannot find.
    fields = done.stdout.split(b"\0")
    if done.returncode != 1 or not re.fullmatch(rb"[0-9a-f]{40,64}", fields[0]):
        raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
    return sorted({f.decode("utf-8", "surrogateescape") for f in fields[1:] if f})


def conflict_text(files):
    """What the bot tells the author of a pull request that conflicts with
    main: in which files, and whose move it is. Pure.

    A file name is the author's own text and would be read as Markdown, so
    only a plain name is shown; the others are counted.
    """
    shown = [f for f in files if PLAIN_PATH.match(f)][:CONFLICTS_SHOWN]
    rest = len(files) - len(shown)
    lines = [f"- `{f}`" for f in shown] + ([f"- and {rest} more"] if rest else [])
    text = ("This pull request conflicts with `main` in:\n\n" + "\n".join(lines)
            + "\n\nGitHub runs no checks on a pull request that conflicts, so nothing here moves until the conflict is gone.\n\n")
    if all(f in SELF_MERGING for f in files):
        return text + ("Each of these is a list that the maintainers' landing script merges by itself, so a maintainer "
                       "can land this as it is, and you don't need to do anything. To start the checks sooner, merge "
                       "`main` into your branch yourself and push.")
    return text + ("This one is your move: merge `main` into your branch, resolve the files above, and push. "
                   "The checks start again on that push.")


def collect(base, head, cwd=ROOT, max_files=None):
    """What merging head into base changes, file by file, read as data.

    Returns a list of dicts: path, status, old_mode, new_mode, data (bytes or
    None), old (bytes or None). Raises on anything git cannot answer, a merge
    conflict included; the caller treats that as `unreadable`.
    """
    tree = merge_result(base, head, cwd)
    raw = _git(["diff", "--raw", "--no-abbrev", "-z", "--no-renames", "--no-ext-diff", "--no-textconv",
                base, tree], cwd)
    fields = raw.split(b"\0")
    files = []
    i = 0
    while i < len(fields) - 1:
        meta = fields[i].decode("ascii")
        path = fields[i + 1].decode("utf-8", "surrogateescape")
        i += 2
        old_mode, new_mode, old_sha, new_sha, status = meta.lstrip(":").split()
        files.append({"path": path, "status": status[0], "old_mode": old_mode,
                      "new_mode": new_mode, "old_sha": old_sha, "new_sha": new_sha})
    if max_files is not None and len(files) > max_files:
        return files  # too many to read: `size` holds it without reading blobs
    for f in files:
        f["data"] = _blob(f["new_sha"], f["new_mode"], cwd)
        f["old"] = _blob(f["old_sha"], f["old_mode"], cwd)
    return files


def _blob(sha, mode, cwd):
    if set(sha) == {"0"} or mode not in ("100644", "100755", "120000"):
        return None
    return _git(["cat-file", "blob", sha], cwd)


def tree_context(ref="HEAD", cwd=ROOT):
    """What the gate compares a PR with: main's paths and the web hosts it links to."""
    paths = _git(["ls-tree", "-r", "-z", "--name-only", ref], cwd).split(b"\0")
    lower = {}
    for p in paths:
        if p:
            s = p.decode("utf-8", "surrogateescape")
            lower[s.lower()] = s
            # Every folder too, with a trailing slash: `Antt-Core/x.rs` must not
            # pass as a new path when it lands in `antt-core/` on macOS or Windows.
            parts = s.split("/")
            for i in range(1, len(parts)):
                d = "/".join(parts[:i]) + "/"
                lower.setdefault(d.lower(), d)
    hosts = set()
    out = subprocess.run(["git", "grep", "-I", "-h", "-o", "-E", r"https?://[A-Za-z0-9.-]+", ref],
                         cwd=cwd, capture_output=True, text=True, errors="replace").stdout
    for m in LINK.finditer(out):
        hosts.add(m.group(1).lower().rstrip("."))
    return lower, hosts


# ---------- the rules ----------

def _lines(data):
    return data.split("\n") if data else []


def added_lines(f):
    """The lines a file gains, as text (a multiset difference: order does not matter here)."""
    new = f.get("text")
    if new is None:
        return []
    old = f["old"].decode("utf-8", "replace") if f.get("old") is not None else ""
    gained = collections.Counter(_lines(new)) - collections.Counter(_lines(old))
    return list(gained.elements())


def removed_lines(f):
    """The lines a file loses, as text: all of them when it is deleted."""
    old = f["old"].decode("utf-8", "replace") if f.get("old") is not None else ""
    return list((collections.Counter(_lines(old)) - collections.Counter(_lines(f.get("text") or ""))).elements())


def changed_line_count(f):
    return len(added_lines(f)) + len(removed_lines(f))


def _is_proved(path):
    """Rattle code of the compiler and the library, or a proof about it: `cargo rattle prove` reads it."""
    return path.startswith(("rattle/compiler/", "rattle/library/")) and path.endswith((".rt", ".antt"))


def _is_opaque(line):
    """A long run of letters and digits that is neither a ruled line nor a path."""
    for m in OPAQUE.finditer(line):
        run = m.group()
        if len(set(run)) > 1 and not all(PATH_PART.fullmatch(part) for part in run.split("/")):
            return True
    return False


def _is_build_file(path):
    parts = path.split("/")
    name = parts[-1]
    if name in BUILD_NAMES or any(fnmatch.fnmatchcase(name, g) for g in BUILD_GLOBS):
        return True
    return any(p in BUILD_DIRS for p in parts[:-1])


def _bad_path(path, tree_lower):
    if not path.isascii() or any(ord(c) < 32 or ord(c) == 127 for c in path):
        return True
    for part in path.split("/"):
        low = part.lower()
        if part in ("", ".", "..") or part.startswith("-") \
                or (low.startswith(".git") and low != ".github"):
            return True
    other = tree_lower.get(path.lower())
    if other is not None and other != path:
        return True
    parts = path.split("/")
    for i in range(1, len(parts)):
        d = "/".join(parts[:i]) + "/"
        other = tree_lower.get(d.lower())
        if other is not None and other != d:
            return True
    return False


# Marks that draw nothing, so they can carry hidden data: the variation selectors (text, emoji, supplement and
# Mongolian) and the combining grapheme joiner. crate_index._BAD_TEXT refuses the same characters.
_HIDDEN_MARKS = re.compile("[\u034f\u180b-\u180f\ufe00-\ufe0f\U000e0100-\U000e01ef]")


def _invisible(line):
    for c in line:
        if c == "\t":
            continue
        cat = unicodedata.category(c)
        if cat in ("Cf", "Co", "Cs", "Cc") or c in "\u2028\u2029" or _HIDDEN_MARKS.match(c):
            return True
    return False


STRING = re.compile(r'"(?:\\.|[^"\\])*"' + r"|'(?:\\.|[^'\\])*'")
COMMENT = re.compile(r"(//|--\s|#\s|/\*).*$")


# Letters that pass for Latin ones in most fonts. Math letters such as the
# Greek lambda or the double-struck N are common in AnTT and pass.
GREEK_LOOKALIKES = set("\u0391\u0392\u0395\u0396\u0397\u0399\u039a\u039c\u039d\u039f\u03a1\u03a4\u03a5\u03a7"
                       "\u03bf\u03bd\u03b9")
LOOKALIKE_SCRIPTS = ("CYRILLIC", "ARMENIAN", "CHEROKEE", "FULLWIDTH LATIN", "LATIN LETTER DOTLESS",
                     "LATIN SMALL LETTER DOTLESS")


def _foreign_letter(line):
    """A letter that looks like a Latin one, in code outside strings and comments.

    That is how two names that read the same can mean different things
    (Cyrillic `a` for Latin `a`). Math letters and symbols pass, and so does
    anything inside quotes or after a comment marker on the same line.
    """
    if line.isascii():
        return False
    code = COMMENT.sub("", STRING.sub('""', line))
    for c in code:
        if c.isascii():
            continue
        if c in GREEK_LOOKALIKES or unicodedata.name(c, "").startswith(LOOKALIKE_SCRIPTS):
            return True
    return False


def file_reasons(f, ctx):
    """Reasons that one file holds the PR. Pure."""
    rules, policy = ctx["owners"], ctx["policy"]
    path = f["path"]
    out = set()
    if owned(path, rules):
        out.add("owned")
    if _bad_path(path, ctx["tree_lower"] if f["status"] == "A" else {}):
        out.add("path")
    modes = {f["old_mode"], f["new_mode"]} - {"000000"}
    kept_executable = f["status"] == "M" and f["old_mode"] == f["new_mode"] == "100755"
    if modes != {"100644"} and not kept_executable:
        out.add("mode")
    if _is_build_file(path):
        out.add("build-file")
    data = f.get("data")
    f["text"] = None
    if data is not None:
        if len(data) > policy["max_file_bytes"]:
            out.add("size")
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            out.add("binary")
            return out
        if "\0" in text or "\r" in text:
            out.add("binary")
            return out
        f["text"] = text
    elif f["status"] != "D":
        out.add("mode")  # a gitlink or something git did not give as a blob
        return out
    is_md = path.endswith(".md")
    prose = is_md or path in SHARED_LISTS  # a lesson is one long line of words
    for line in added_lines(f):
        if _invisible(line):
            out.add("invisible")
        if not is_md and _foreign_letter(line):
            out.add("non-ascii")
        if path not in GENERATED and ((not prose and len(line) > MAX_LINE) or _is_opaque(line)):
            out.add("opaque")
        for m in LINK.finditer(line):
            host = m.group(1).lower().rstrip(".")
            if host not in ctx["known_hosts"] and not EXAMPLE_HOST.fullmatch(host):
                out.add("link")
        if not is_md and AXIOM.search(line):
            out.add("axiom")
    if path in SHARED_LISTS and removed_lines(f):
        out.add("list")
    if path.endswith(".rs") and any(UNSAFE.search(line) for line in added_lines(f) + removed_lines(f)):
        out.add("unsafe")
    return out


def checks_reasons(checks):
    """Every check on the head finished and passed, and the required ones ran in Actions."""
    if not checks:
        return {"ci"}
    for c in checks:
        if c.get("name") in ADVISORY:
            continue
        if c.get("status") != "completed" or c.get("conclusion") not in PASSING:
            return {"ci"}
    for name in REQUIRED_CHECKS:
        if not any(c.get("name") == name and c.get("app") == "github-actions"
                   and c.get("conclusion") == "success" for c in checks):
            return {"ci"}
    return set()


LANDING = "devloop --landing (Linux x86-64)"


def untested(files, checks):
    """True when a change to antt code lacks a passed landing gate.

    ci-ok only builds antt and checks std; the tests run in the landing gate, which
    is advisory (#5). So the bot merges antt code only after that gate passed.
    """
    code = any(f["path"].startswith("antt/") and not f["path"].startswith("antt/docs/")
               and not f["path"].endswith(".md") for f in files)
    return code and not any(c.get("name") == LANDING and c.get("app") == "github-actions"
                            and c.get("conclusion") == "success" for c in checks or [])


def is_reconcile(pr):
    return (pr.get("head_ref") == RECONCILE_BRANCH and pr.get("same_repo")
            and pr.get("author_login") == "github-actions[bot]")


def answered(pr, files, ctx):
    """The reasons that a core maintainer's approval of this head answers. Pure.

    A path that is the owner's alone stays held until the owner approved the commit too (trusted_base.approved()):
    the bot asks GitHub for that itself, so a check run with the right name can't stand in for it.
    """
    if not pr.get("approved_by_core"):
        return set()
    if any(owner_alone(f["path"], ctx["owners"]) for f in files) and not pr.get("approved_by_owner"):
        return BY_APPROVAL - {"owned"}
    return BY_APPROVAL


def core_approval(reviews, core, author_side, head):
    """Who of the core maintainers approved this very commit and holds to it, or None. Pure.

    reviews: as GitHub lists them, oldest first. core: lower-cased logins. author_side: the lower-cased logins of
    the PR's author and of everyone with a commit in it, who can't approve their own work.
    """
    newest = {}
    for r in reviews:
        if r.get("state") in ("APPROVED", "CHANGES_REQUESTED", "DISMISSED"):
            newest[review_hold.login(r.get("user"))] = r
    for who, r in sorted(newest.items()):
        if who in core - author_side and r["state"] == "APPROVED" and r.get("commit_id") == head:
            return who
    return None


def without_replaced(checks):
    """The checks, less each cancelled one that a newer run of the same name and app replaced. Pure.

    A run that was cancelled says nothing about the code, and the pump starts it again as another run. Only a
    cancelled one is dropped: a failure holds until its own run passes, so no second run of that name can hide it.
    """
    newest = {}
    for c in checks:
        key = (c.get("name"), c.get("app"))
        newest[key] = max(newest.get(key, ""), c.get("started") or "")
    return [c for c in checks if c.get("conclusion") != "cancelled"
            or (c.get("started") or "") >= newest[(c.get("name"), c.get("app"))]]


def judge(pr, files, checks, ctx):
    """("auto", []) or ("hold", sorted reason codes). Pure: no I/O."""
    policy = ctx["policy"]
    reasons = set()
    if not policy["enabled"] or ctx.get("switch") != "on":
        reasons.add("off")
    if pr.get("draft") or pr.get("state") != "open" or pr.get("base_ref") != "main" \
            or pr.get("mergeable") is not True:
        reasons.add("state")
    labels = {x.lower() for x in pr.get("labels", [])}
    if "hold" in labels or pr.get("changes_requested"):
        reasons.add("objection")
    if pr.get("open_threads"):
        # Branch protection refuses the merge while a conversation is open.
        reasons.add("threads")
    if pr.get("moved"):
        reasons.add("moved")
    reasons |= checks_reasons(checks)

    if files is None:
        if not pr.get("moved"):
            reasons.add("unreadable")
        return "hold", sorted(reasons)

    if is_reconcile(pr):
        ok = (len(files) == 1 and files[0]["path"] == RECONCILE_FILE
              and files[0]["old_mode"] == files[0]["new_mode"] == "100644"
              and ctx.get("regenerated") is not None and files[0].get("data") == ctx["regenerated"]
              and pr.get("based_on_main"))
        if not ok:
            reasons.add("generated")
        return ("hold", sorted(reasons)) if reasons else ("auto", [])

    if ctx.get("main_red"):
        reasons.add("main-red")
    if pr.get("author_id") in policy["blocked_ids"] or pr.get("author_type") != "User":
        reasons.add("author")
    allowed = {pr.get("author_id")} | set(policy["fixup_author_ids"])
    for cid in pr.get("commit_author_ids", []):
        if cid is not None and cid not in allowed:
            reasons.add("identity")
    if len(files) > policy["max_files"] or pr.get("commits", 0) > policy["max_commits"]:
        reasons.add("size")
        return "hold", sorted(reasons)
    lines = 0
    for f in files:
        reasons |= file_reasons(f, ctx)
        lines += changed_line_count(f)
    if lines > policy["max_changed_lines"]:
        reasons.add("size")
    if untested(files, checks):
        reasons.add("untested")
    if any(_is_proved(f["path"]) for f in files):
        reasons.add("unproved")
    if not files:
        reasons.add("state")
    if pr.get("age_minutes", 0) < policy["min_age_minutes"]:
        reasons.add("too-new")
    if ctx.get("author_merges_today", 0) >= policy["author_merges_per_day"] \
            or ctx.get("repo_merges_today", 0) >= policy["repo_merges_per_day"]:
        reasons.add("rate")
    reasons -= answered(pr, files, ctx)
    return ("hold", sorted(reasons)) if reasons else ("auto", [])


def ci_reasons(pr, files, ctx):
    """May the bot approve a first-time contributor's CI run for this head? Pure.

    Approving a run only spends runner time (a fork's run has a read-only token
    and no secrets), so this is the cheap subset: no workflow or other owned
    file, nothing opaque, and the caps.
    """
    policy = ctx["policy"]
    reasons = set()
    if pr.get("author_id") in policy["blocked_ids"] or pr.get("author_type") != "User":
        reasons.add("author")
    if files is None:
        return {"unreadable"} | reasons
    if len(files) > policy["max_files"]:
        return reasons | {"size"}
    for f in files:
        r = file_reasons(f, ctx)
        reasons |= r & {"owned", "mode", "binary", "invisible", "opaque", "path", "size"}
    if ctx.get("author_ci_today", 0) >= policy["first_time_ci_per_author_per_day"] \
            or ctx.get("repo_ci_today", 0) >= policy["first_time_ci_per_day"]:
        reasons.add("rate")
    return reasons


def explain(codes):
    return "\n".join(f"- `{c}`: {REASONS.get(c, c)}" for c in codes)


if __name__ == "__main__":
    if sys.argv[1:] == ["--explain"]:
        print(explain(sorted(REASONS)))
        sys.exit(0)
    print(__doc__, file=sys.stderr)
    sys.exit(2)
