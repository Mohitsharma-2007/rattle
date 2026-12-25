#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The read-only bot of the package index (step 4 of rfcs/0554-package-index.md).

It runs in the index repository (`openrattleorg/crates-index`), from a workflow that checks this repository out at a
pinned commit. It reads every open pull request of the index as git data, asks `crate_index.py` (V1 to V3) whether
the change may merge, and writes the verdict as a comment. It merges nothing: maintainers merge by hand.

  crate_index_bot.py validate --repo OWNER/NAME --index CHECKOUT [--max-prs N] [--deadline SECONDS] [--now ISO]
      Job 1, with a read-only token. CHECKOUT is a clone of the index at `main`, with its whole history. It reads the
      open pull requests against `main` (not one with the label `hold`), the most recently updated first, at most N
      (30) of them, and stops starting new ones after SECONDS (1200): those it did not reach are named in the log and
      are read by the next run. For each it fetches `refs/pull/N/head`, checks that this is the commit the API named,
      merges it into `main` in memory (`git merge-tree`, so the change is the pull request's own and a branch that fell
      behind does not look like a change of other files), writes both trees as plain folders, and runs the validator
      on them. It prints the verdicts as one JSON line, `verdicts=...`, and `errors=N` to the file named by
      $GITHUB_OUTPUT (and to stdout when that is not set). It also runs the validator's `lint` on `main`.
      A pull request is never an error of the run for what it contains: a name that cannot be a file, a file where
      main has a folder, a link or a submodule are verdicts. An error is a failure of the runner or of GitHub.
  crate_index_bot.py comment --repo OWNER/NAME [--dry-run]
      Job 2, with the token that may comment. It reads the verdicts from $CARGO_RATTLE_VERDICTS, checks their shape (they
      come from a job that read a stranger's files), and posts or updates one comment per pull request.

It never checks a pull request out, never runs, builds or imports a file from one, and never gives the validator or git
the token. Text that came from a pull request is shown only inside a fenced code block, as printable ASCII with the
backtick and the at sign replaced, so that it cannot close the block, make a link or mention anyone. Standard library
only. Python 3.13 and 3.14.
"""
import argparse
import datetime
import errno
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

BOT_LOGIN = "github-actions[bot]"
MARKER = "<!-- crate-index-bot v1 "
HOLD_LABEL = "hold"
MOST_PRS = 30  # pull requests read in one run
DEADLINE = 1500  # seconds a run may take; the workflow's own limit is longer
RESERVE = 300  # seconds before the deadline after which no new pull request is started
MOST_CHANGED = 100  # changed paths that are read; more is refused as `change-count`
# bytes of a file that are kept: one more than a package file may have (the validator's MOST_FILE)
MOST_BLOB = (1 << 20) + 1
MOST_DETAIL = 400  # characters of a reason in a comment
MOST_VERDICTS = 50
MOST_JSON = 1 << 20  # job outputs may not be larger
NEW_NAMES_WINDOW = datetime.timedelta(hours=24)
MOST_PAGES = 5  # pages of 100 that are read when counting the last 24 hours
GIT_TIMEOUT = 300
VALIDATOR_TIMEOUT = 300
STATUS_OF_EXIT = {0: "ok", 1: "refuse", 2: "hold"}
RULES = {"V1", "V2", "V3", "V4", "bot"}
MOST_PART = 255  # bytes of one name in a path: what a file system takes
MOST_PATH = 1000  # bytes of a whole path, with a margin below the 4096 of Linux
# errors of the file system that a pull request causes by what it contains, not a fault of the runner
PATH_ERRORS = {errno.ENAMETOOLONG, errno.ENOTDIR, errno.EISDIR, errno.EEXIST, errno.EINVAL, errno.ELOOP,
               errno.ENOTEMPTY}
# What the bot does not check yet. When V4 to V7 land and the pinned validator runs them, this text goes.
UNCHECKED = "the download, the hash and the size of the archive, the zip and its manifest (V4 to V7)"

_SHA = re.compile(r"[0-9a-f]{40}")
_CODE = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")
_LOGIN = re.compile(r"[A-Za-z0-9][A-Za-z0-9-]{0,38}")
_NEW_FILE = re.compile(r"packages/[a-z0-9]{2}/[a-z][a-z0-9]*\.json")
_PACKAGE_FILE = re.compile(r"packages/[^/]+/[^/]+\.json")


class BotError(Exception):
    """Something went wrong that is not a verdict about a pull request. The run reports it and goes on."""


class PullProblem(BotError):
    """The pull request cannot be read, and the cause is the pull request (its size, its history). It becomes a `hold`
    verdict that a maintainer looks at, never an error of the run, so that no pull request can keep the run red."""


class TooMany(PullProblem):
    """A list that the bot reads is longer than it reads (reviews, merged pull requests): it will not guess."""


class Moved(BotError):
    """The pull request got a new commit while it was read. The next run reads it again."""


_END = None  # time.monotonic() at which the run must be over; None in the tests that call functions directly


def budget(seconds):
    """`seconds`, or what is left of the run if that is less (at least one second)."""
    return seconds if _END is None else max(1, min(seconds, int(_END - time.monotonic())))


def log(text):
    # Every line starts with "bot: " so that text from a pull request can never begin a workflow command (`::`).
    print("bot: " + ascii_text(text, 300), flush=True)


def ascii_text(value, limit=MOST_DETAIL):
    """Text from anywhere as one line of printable ASCII, cut short. A backtick becomes an apostrophe, so that it cannot
    close a fenced block, and the at sign is written as \\u0040, so that it mentions nobody."""
    text = value if isinstance(value, str) else repr(value)
    out = []
    for char in text:
        if char == "`":
            out.append("'")
        elif char == "@":
            out.append("\\u0040")
        elif " " <= char <= "~":
            out.append(char)
        else:
            out.append("?")
    cut = "".join(out)
    return cut if len(cut) <= limit else cut[:limit - 3] + "..."


# ---------------------------------------------------------------------------------------------------------------------
# GitHub, only through `gh api`.


def gh(args, *, body=None):
    """One `gh api` call. `body` (a dictionary) is sent as the JSON request on stdin. Returns the parsed answer."""
    cmd = ["gh", "api", *args] + (["--input", "-"] if body is not None else [])
    try:
        done = subprocess.run(cmd, input=None if body is None else json.dumps(body).encode(), capture_output=True,
                              timeout=budget(120))
    except (OSError, subprocess.TimeoutExpired) as error:
        raise BotError("gh api %s: %s" % (args[0] if args[0] != "-X" else args[1], type(error).__name__)) from None
    if done.returncode != 0:
        raise BotError("gh api failed (%d): %s" % (
            done.returncode, ascii_text(done.stderr.decode("utf-8", "replace"), 200)))
    try:
        return json.loads(done.stdout.decode("utf-8")) if done.stdout.strip() else None
    except ValueError:
        raise BotError("gh api answered something that is not JSON") from None


def get(path, **query):
    args = ["-X", "GET", path]
    for key, value in query.items():
        args += ["-f", "%s=%s" % (key, value)]
    return gh(args)


def pages(path, limit=MOST_PAGES, strict=True, **query):
    """The items of a list endpoint, page by page (100 each), up to `limit` pages. If the last page is still full,
    there may be more: that is an error when `strict`, so that a list is never silently short."""
    for number in range(1, limit + 1):
        items = get(path, per_page=100, page=number, **query)
        if type(items) is not list:
            raise BotError("%s did not answer a list" % path)
        yield from items
        if len(items) < 100:
            return
    if strict:
        raise TooMany("%s has more than %d items" % (path, limit * 100))


def parse_time(text):
    return datetime.datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=datetime.timezone.utc)


def new_names_of(repo, number):
    """How many new package files the pull request `number` adds."""
    return sum(1 for file in pages("repos/%s/pulls/%d/files" % (repo, number), limit=3)
               if file.get("status") == "added" and _NEW_FILE.fullmatch(file.get("filename", "")))


def recent_new_names(repo, user_id, now, number=None, open_prs=()):
    """How many new names this account added in the 24 hours before `now`: the files that its merged pull requests
    added under packages/. Maintainers merge by hand, so the pull request is the record of who added a name. The account's
    open pull requests with a lower number than `number` count too (RFC, V2): else a hundred of them could be opened
    in one window, each seen against the merged ones only. The oldest of them is judged first and the others after it."""
    cutoff = now - NEW_NAMES_WINDOW
    count = 0
    for pr in pages("repos/%s/pulls" % repo, state="closed", sort="updated", direction="desc"):
        if parse_time(pr["updated_at"]) < cutoff:
            break  # newest first: every later one is older
        merged = pr.get("merged_at")
        if merged and parse_time(merged) >= cutoff and pr["user"]["id"] == user_id:
            count += new_names_of(repo, pr["number"])
    if number is not None:
        for pr in open_prs:  # the open pull requests that the run listed
            if pr["user"]["id"] == user_id and pr["number"] < number:
                count += new_names_of(repo, pr["number"])
    return count


def approvals(repo, number, head):
    """(id, login) of the accounts whose latest review of this exact commit is an approval. The login is the one that
    GitHub gives the account in the review: the validator holds the `login` of an added owner to it."""
    latest = {}
    for review in pages("repos/%s/pulls/%d/reviews" % (repo, number)):
        if review.get("commit_id") == head and review.get("user"):
            latest[review["user"]["id"]] = (review.get("state"), review["user"].get("login", ""))
    return sorted((ident, login) for ident, (state, login) in latest.items() if state == "APPROVED")


# ---------------------------------------------------------------------------------------------------------------------
# Git, on data only: nothing is checked out and nothing from a pull request runs.


def git_env():
    """What git gets: no token. It reads a stranger's objects, and a bug in git must find nothing to take."""
    keep = ("PATH", "HOME", "SYSTEMROOT", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM")
    env = {key: os.environ[key] for key in keep if key in os.environ}
    return dict(env, GIT_TERMINAL_PROMPT="0", GIT_NO_LAZY_FETCH="1", LC_ALL="C.UTF-8")


# what git says when it refuses the objects of a pull request (the fsck of a fetch), as against a network that failed
_BAD_OBJECTS = ("fsck", "corrupt", "invalid", "bad object", "malformed", "missing tree", "unable to read")


def git(repo, *args, timeout=GIT_TIMEOUT, check=True, problem=False):
    """Run git. A failure is a BotError, or a PullProblem when `problem` (it was reading a pull request's data)."""
    done = subprocess.run(["git", "-C", repo, *args], capture_output=True, timeout=budget(timeout), env=git_env())
    if check and done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace")
        refused = args[0] == "fetch" and any(word in said.lower() for word in _BAD_OBJECTS)
        kind = PullProblem if problem or refused else BotError
        raise kind("git %s failed (%d): %s" % (args[0], done.returncode, ascii_text(said, 200)))
    return done


class Blobs:
    """`git cat-file --batch`: file contents by object id, cut at MOST_BLOB bytes (a longer file is still too long).
    A read that fails leaves the process out of step, so it is replaced; `restart()` does the same after any failure."""

    def __init__(self, repo):
        self.repo = repo
        self.process = None
        self.restart()

    def restart(self):
        if self.process is not None:
            self.process.kill()
            self.process.wait()
            for pipe in (self.process.stdin, self.process.stdout):
                try:
                    pipe.close()
                except OSError:
                    pass  # a pipe to a dead process
        self.process = subprocess.Popen(["git", "-C", self.repo, "cat-file", "--batch"], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=git_env())

    def read(self, oid):
        try:
            return self._read(oid)
        except PullProblem:
            self.restart()
            raise

    def _read(self, oid):
        self.process.stdin.write(oid.encode() + b"\n")
        self.process.stdin.flush()
        header = self.process.stdout.readline().split()
        if len(header) == 2 and header[1] == b"missing":
            return b"x" * MOST_BLOB  # not downloaded because it is larger than a package file may be: it is "too long"
        if len(header) != 3 or header[1] != b"blob":
            raise PullProblem("object %s is not a readable file" % ascii_text(oid, 64))
        left = int(header[2])
        kept = []
        have = 0
        while left:
            piece = self.process.stdout.read(min(left, 1 << 16))
            if not piece:
                raise PullProblem("git ended in the middle of a file")
            left -= len(piece)
            if have < MOST_BLOB:
                kept.append(piece[:MOST_BLOB - have])
                have += len(kept[-1])
        self.process.stdout.read(1)  # the newline after the content
        return b"".join(kept)

    def close(self):
        try:
            self.process.stdin.close()
            self.process.wait(timeout=30)
        except (OSError, subprocess.TimeoutExpired):
            self.process.kill()
        finally:
            self.process.stdout.close()


def list_tree(repo, tree):
    """(mode, oid, path) of every entry below `tree`, from `git ls-tree -r -z`."""
    data = git(repo, "ls-tree", "-r", "-z", "--full-tree", tree, problem=True).stdout
    found = []
    for item in data.split(b"\0"):
        if item:
            meta, path = item.split(b"\t", 1)
            mode, _, oid = meta.decode().split(" ")
            found.append((mode, oid, path.decode("utf-8", "surrogateescape")))
    return found


def diff_tree(repo, old, new):
    """(status, old mode, new mode, new oid, path) of every file that differs, from `git diff-tree -r -z`."""
    data = git(repo, "diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", old, new,
               problem=True).stdout.split(b"\0")
    found = []
    index = 0
    while index + 1 < len(data) and data[index]:
        meta = data[index].decode().lstrip(":").split(" ")
        found.append((meta[4][0], meta[0], meta[1], meta[3], data[index + 1].decode("utf-8", "surrogateescape")))
        index += 2
    return found


def safe_path(path):
    """A path that stays below the folder it is written into, and that a file system takes."""
    parts = path.split("/")
    if not path or path.startswith("/") or len(path.encode("utf-8", "surrogateescape")) > MOST_PATH:
        return False
    return all(part not in ("", ".", "..") and part.lower() != ".git" and "\0" not in part and "\\" not in part
               and len(part.encode("utf-8", "surrogateescape")) <= MOST_PART for part in parts)


def remove(full):
    """Whatever is at `full` (a file, a link or a whole folder) is gone. It is a copy of ours, never the checkout."""
    if os.path.isdir(full) and not os.path.islink(full):
        shutil.rmtree(full)
    elif os.path.lexists(full):
        os.unlink(full)  # never write through a hard link that another tree shares


def write_entry(root, path, mode, data):
    """Write one file. A file where the old tree has a folder replaces it. (A folder where it had a file needs nothing:
    diff_tree lists the deleted file before the files below its name.)"""
    full = os.path.join(root, *path.split("/"))
    os.makedirs(os.path.dirname(full), exist_ok=True)
    remove(full)
    if mode == "120000":
        # a link is written so that the validator refuses it; nothing follows it
        os.symlink(data.decode("utf-8", "surrogateescape"), full)
        return
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    with os.fdopen(os.open(full, flags, 0o644), "wb") as file:
        file.write(data)
    if mode == "100755":
        os.chmod(full, 0o755)


class TreeRefused(Exception):
    """A tree that cannot be written as plain folders: the validator's own code and words for it."""

    def __init__(self, code, detail):
        super().__init__(code, detail)
        self.code, self.detail = code, detail


def materialize(repo, tree, root, blobs):
    """Write the whole `tree` below the empty folder `root`."""
    for mode, oid, path in list_tree(repo, tree):
        if not safe_path(path):
            raise TreeRefused("path-form", "the path %s is not a plain path of the index" % ascii_text(path, 80))
        if mode == "160000":
            raise TreeRefused("tree-special", "%s is a submodule, which an index has none of" % ascii_text(path, 80))
        try:
            write_entry(root, path, mode, blobs.read(oid))
        except OSError as error:
            if error.errno not in PATH_ERRORS:
                raise
            raise TreeRefused("path-form", "the path %s cannot be a file of the index" % ascii_text(path, 80)) from None


def link_tree(source, target):
    """`target` (new) holds the same files as `source`, as hard links; a file is written anew before it is changed."""
    os.makedirs(target)
    with os.scandir(source) as entries:
        for entry in entries:
            there = os.path.join(target, entry.name)
            if entry.is_symlink():
                os.symlink(os.readlink(entry.path), there)
            elif entry.is_dir(follow_symlinks=False):
                link_tree(entry.path, there)
            else:
                try:
                    os.link(entry.path, there)
                except OSError:
                    shutil.copy2(entry.path, there)


def apply_changes(root, changes, blobs):
    """Make the tree at `root` (a copy of the old one) the new one, from diff_tree()'s list."""
    # Removals first: nothing the new tree writes is on disk yet, so no path is read through it.
    for status, _, new_mode, oid, path in sorted(changes, key=lambda change: change[0] != "D"):
        if not safe_path(path):
            raise TreeRefused("path-form", "the path %s is not a plain path of the index" % ascii_text(path, 80))
        full = os.path.join(root, *path.split("/"))
        if status == "D":
            try:
                remove(full)
            except OSError as error:
                if error.errno not in PATH_ERRORS:
                    raise
            continue
        if new_mode == "160000":
            raise TreeRefused("tree-special", "%s is a submodule, which an index has none of" % ascii_text(path, 80))
        try:
            write_entry(root, path, new_mode, blobs.read(oid))
        except OSError as error:
            if error.errno not in PATH_ERRORS:
                raise
            raise TreeRefused("path-form", "the path %s cannot be a file of the index" % ascii_text(path, 80)) from None


# ---------------------------------------------------------------------------------------------------------------------
# One pull request.


def verdict(number, head, status, code, rule, detail):
    return {"pr": number, "head": head, "status": status, "code": code, "rule": rule, "detail": ascii_text(detail)}


def scrubbed_env():
    """What the validator gets: nothing of ours, in particular no token."""
    return {"PATH": os.environ.get("PATH", ""), "LC_ALL": "C.UTF-8", "PYTHONDONTWRITEBYTECODE": "1"}


def run_validator(validator, args, timeout=VALIDATOR_TIMEOUT):
    """(exit code, parsed JSON) of the validator's command line, in isolated mode."""
    try:
        done = subprocess.run([sys.executable, "-I", "-B", validator, *args, "--json"], capture_output=True,
                              timeout=budget(timeout), env=scrubbed_env(), cwd=tempfile.gettempdir())
    except subprocess.TimeoutExpired:
        raise BotError("the validator took more than %d seconds" % timeout) from None
    if done.returncode not in STATUS_OF_EXIT:
        raise BotError("the validator gave no verdict (exit %d): %s" % (
            done.returncode, ascii_text(done.stderr.decode("utf-8", "replace"), 200)))
    try:
        answer = json.loads(done.stdout.decode("ascii"))
    except ValueError:
        raise BotError("the validator's answer is not JSON") from None
    if type(answer) is not dict or answer.get("status") != STATUS_OF_EXIT[done.returncode]:
        raise BotError("the validator's answer and its exit code disagree")
    return answer


def check_pull(repo_dir, repo, pr, main_oid, main_tree, main_dir, blobs, validator, now, work, open_prs=()):
    """The verdict (a dictionary) of one pull request, or a BotError."""
    number, head = pr["number"], pr["head"]["sha"]
    ref = "refs/crates/pr-%d" % number
    # A file larger than a package file may be is not downloaded: its content cannot matter, and it would fill the disk.
    git(repo_dir, "fetch", "--quiet", "--no-tags", "--filter=blob:limit=%d" % MOST_BLOB, "origin",
        "+refs/pull/%d/head:%s" % (number, ref))
    got = git(repo_dir, "rev-parse", "--verify", ref + "^{commit}", problem=True).stdout.decode().strip()
    if got != head:
        raise Moved("pull request %d moved while it was read (the API said %s, git has %s); the next run reads it" % (
            number, head[:7], got[:7]))
    merge = git(repo_dir, "merge-tree", "--write-tree", "--no-messages", main_oid, head, check=False)
    text = merge.stdout.decode("utf-8", "replace")
    if merge.returncode == 1:
        return verdict(number, head, "refuse", "merge-conflict", "bot",
                       "the change does not merge into main without a conflict; update the branch from main")
    if merge.returncode != 0 or not _SHA.fullmatch(text.split("\n", 1)[0]):
        if "unrelated histories" in merge.stderr.decode("utf-8", "replace"):
            return verdict(number, head, "refuse", "unrelated-history", "bot",
                           "the branch has no history in common with main")
        raise PullProblem("git merge-tree failed (%d): %s" % (
            merge.returncode, ascii_text(merge.stderr.decode("utf-8", "replace"), 200)))
    new_tree = text.split("\n", 1)[0]
    changes = diff_tree(repo_dir, main_tree, new_tree)
    if len(changes) > MOST_CHANGED:
        return verdict(number, head, "refuse", "change-count", "V1",
                       "%d files changed, and exactly one file of packages/ may" % len(changes))
    new_dir = os.path.join(work, "new-%d" % number)
    try:
        link_tree(main_dir, new_dir)
        apply_changes(new_dir, changes, blobs)
    except TreeRefused as refused:
        return verdict(number, head, "refuse", refused.code, "V1", refused.detail)
    args = ["check", main_dir, new_dir, "--author", str(pr["user"]["id"])]
    login = pr["user"].get("login", "")
    if _LOGIN.fullmatch(login):
        args.append("--author-login=" + login)
    try:
        if any(_PACKAGE_FILE.fullmatch(path) for _, _, _, _, path in changes):
            for ident, who in approvals(repo, number, head):
                args += ["--approved", str(ident)]
                if _LOGIN.fullmatch(who):
                    args.append("--approved-login=%d=%s" % (ident, who))
        if any(status == "A" and _NEW_FILE.fullmatch(path) for status, _, _, _, path in changes):
            args += ["--recent-new-names", str(recent_new_names(repo, pr["user"]["id"], now, number, open_prs))]
    except TooMany as error:  # too many reviews, or too many merged pull requests in a day: a person decides
        return verdict(number, head, "hold", "too-many-records", "bot", str(error))
    answer = run_validator(validator, args)
    code = answer.get("code", "")
    rule = answer.get("rule", "")
    if answer["status"] != "ok" and (not _CODE.fullmatch(code) or rule not in RULES):
        raise BotError("the validator's answer has a code or a rule of a form that is not known")
    return verdict(number, head, answer["status"], code, rule, str(answer.get("detail", "")))


def cmd_validate(args):
    repo_dir = os.path.abspath(args.index)
    now = parse_time(args.now) if args.now else datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0)
    validator = os.path.join(os.path.dirname(os.path.abspath(__file__)), "crate_index.py")
    global _END
    _END = time.monotonic() + args.deadline
    stop_starting = _END - RESERVE
    git(repo_dir, "config", "fetch.fsckObjects", "true")
    main_oid = git(repo_dir, "rev-parse", "--verify", "HEAD^{commit}").stdout.decode().strip()
    main_tree = git(repo_dir, "rev-parse", "--verify", "HEAD^{tree}").stdout.decode().strip()
    verdicts, errors = [], 0
    work = tempfile.mkdtemp(prefix="crate-bot-")
    try:
        main_dir = os.path.join(work, "main")
        os.makedirs(main_dir)
        blobs = Blobs(repo_dir)
        try:
            materialize(repo_dir, main_tree, main_dir, blobs)
            lint = run_validator(validator, ["lint", main_dir])
            if lint["status"] != "ok":
                raise BotError("the index at main is not valid: %s %s" % (
                    lint.get("code"), ascii_text(lint.get("detail", ""), 200)))
        except (TreeRefused, BotError, OSError, subprocess.TimeoutExpired) as error:
            log("the index at main cannot be used: %s" % (error.detail if isinstance(error, TreeRefused) else error))
            emit({"verdicts": [], "errors": 1})
            return 0
        listed = list(pages("repos/%s/pulls" % args.repo, state="open", sort="updated", direction="desc", limit=10,
                          strict=False))
        todo = []
        for pr in listed:
            try:
                names = {label.get("name") for label in pr.get("labels", [])}
                if pr["base"]["ref"] != "main" or pr["base"]["repo"]["full_name"].lower() != args.repo.lower():
                    log("pull request %d is not against main of %s: skipped" % (pr["number"], args.repo))
                elif HOLD_LABEL in names:
                    log("pull request %d has the label %s: skipped" % (pr["number"], HOLD_LABEL))
                elif (pr.get("state") != "open" or not _SHA.fullmatch(pr["head"]["sha"])
                      or type(pr["user"]["id"]) is not int):
                    raise BotError("pull request %d has an unexpected shape" % pr["number"])
                else:
                    todo.append(pr)
            except (KeyError, TypeError, BotError) as error:
                errors += 1
                shown = pr.get("number") if isinstance(pr, dict) else "?"
                log("pull request %s: %s" % (ascii_text(shown, 12), ascii_text(str(error), 200)))
        if len(todo) > args.max_prs:
            log("%d open pull requests; the %d updated last are read in this run, not %s" % (
                len(todo), args.max_prs, ", ".join(str(pr["number"]) for pr in todo[args.max_prs:])))
            todo = todo[:args.max_prs]
        for index, pr in enumerate(todo):
            if time.monotonic() > stop_starting:
                log("out of time: not read in this run, left for the next: %s" % ", ".join(
                    str(left["number"]) for left in todo[index:]))
                break
            try:
                found = check_pull(repo_dir, args.repo, pr, main_oid, main_tree, main_dir, blobs, validator, now, work, listed)
                verdicts.append(found)
                log("pull request %d (%s): %s %s" % (found["pr"], found["head"][:7], found["status"], found["code"]))
            except Moved as error:
                log(str(error))
            except PullProblem as error:
                verdicts.append(verdict(pr["number"], pr["head"]["sha"], "hold", "unreadable", "bot", str(error)))
                log("pull request %d cannot be read: %s" % (pr["number"], error))
                blobs.restart()
            except (BotError, subprocess.TimeoutExpired, KeyError, TypeError, OSError) as error:
                if isinstance(error, subprocess.TimeoutExpired) and time.monotonic() > _END - 2:
                    log("pull request %d: out of time, left for the next run" % pr["number"])
                elif isinstance(error, subprocess.TimeoutExpired):
                    verdicts.append(verdict(pr["number"], pr["head"]["sha"], "hold", "unreadable", "bot",
                                            "a step took more than %d seconds" % GIT_TIMEOUT))
                else:
                    errors += 1
                log("pull request %d: %s" % (pr["number"], ascii_text(str(error) or type(error).__name__, 300)))
                blobs.restart()
            finally:
                shutil.rmtree(os.path.join(work, "new-%d" % pr["number"]), ignore_errors=True)
        blobs.close()
    finally:
        shutil.rmtree(work, ignore_errors=True)
    emit({"verdicts": verdicts, "errors": errors})
    return 0


def emit(result):
    """The verdicts as one line of JSON (ASCII), and the number of errors, as step outputs."""
    line = json.dumps(result["verdicts"], ensure_ascii=True, separators=(",", ":"))
    if len(line) > MOST_JSON:
        raise BotError("the verdicts are larger than a job output may be")
    out = os.environ.get("GITHUB_OUTPUT")
    lines = "verdicts=%s\nerrors=%d\n" % (line, result["errors"])
    if out:
        with open(out, "a", encoding="ascii") as file:
            file.write(lines)
    else:
        sys.stdout.write(lines)


# ---------------------------------------------------------------------------------------------------------------------
# The comment.


def parse_verdicts(raw):
    """The verdict list of job 1, or a BotError. It is strict: it came from a job that read strangers' files."""
    if len(raw) > MOST_JSON:
        raise BotError("the verdicts are too large")
    try:
        items = json.loads(raw) if raw else []
    except ValueError:
        raise BotError("the verdicts are not JSON") from None
    if type(items) is not list or len(items) > MOST_VERDICTS:
        raise BotError("the verdicts are not a short list")
    seen = set()
    for item in items:
        if type(item) is not dict or sorted(item) != ["code", "detail", "head", "pr", "rule", "status"]:
            raise BotError("a verdict has other keys than it should")
        if type(item["pr"]) is not int or not 1 <= item["pr"] < 10 ** 9 or item["pr"] in seen:
            raise BotError("a verdict has a bad pull request number")
        seen.add(item["pr"])
        if type(item["head"]) is not str or not _SHA.fullmatch(item["head"]):
            raise BotError("a verdict has a bad commit")
        if item["status"] not in ("ok", "refuse", "hold"):
            raise BotError("a verdict has a bad status")
        code = item["code"]
        if type(code) is not str or len(code) > 40 or (code and not _CODE.fullmatch(code)):
            raise BotError("a verdict has a bad code")
        if item["rule"] not in RULES | {""}:
            raise BotError("a verdict has a bad rule")
        if type(item["detail"]) is not str or len(item["detail"]) > 2000:
            raise BotError("a verdict has a bad reason")
    return items


HEADLINE = {"ok": "passes V1 to V3, and the archive is not checked", "refuse": "is refused", "hold": "waits for a maintainer"}
NEXT = {
    "ok": "The format, name and owner rules (V1 to V3) pass. The bot does not check %s yet, so a maintainer still "
          "does that by hand before merging; the README says how.",
    "refuse": "This pull request cannot merge as it is. Push a fix, and the bot reads the new commit within about "
              "ten minutes.",
    "hold": "A maintainer has to decide this one; the bot cannot. It checks nothing by hand for you: %s are still "
            "unchecked.",
}


def render(item):
    """The text of the comment. The only words of a stranger in it are `detail`, inside the fenced block, as printable
    ASCII without a backtick or an at sign (ascii_text again here, since the verdict has crossed a job boundary)."""
    status = item["status"]
    reason = ascii_text(item["detail"])
    shown = "ok" if status == "ok" else "%s %s (%s)" % (status, item["code"], item["rule"])
    after = NEXT[status] % UNCHECKED if "%s" in NEXT[status] else NEXT[status]
    return "\n".join([
        "%shead=%s -->" % (MARKER, item["head"]),
        "**package index check of commit `%s`: %s.**" % (item["head"][:7], HEADLINE[status]),
        "",
        "```",
        "%s: %s" % (shown, reason),
        "```",
        "",
        after,
        "",
        "The rules are in the package index RFC under `rfcs/` in the rattle repository. This comment is written by a "
        "workflow and changes when you push.",
    ])


def bot_comment(repo, number):
    """The comment of this bot on the pull request, if there is one. Only its own: a comment by anyone else that begins
    with the marker is not it."""
    for comment in pages("repos/%s/issues/%d/comments" % (repo, number)):
        user = comment.get("user") or {}
        if user.get("login") == BOT_LOGIN and user.get("type") == "Bot" and comment.get("body", "").startswith(MARKER):
            return comment
    return None


def cmd_comment(args):
    items = parse_verdicts(os.environ.get("CARGO_RATTLE_VERDICTS", ""))
    failed = 0
    for item in items:
        number = item["pr"]
        try:
            pr = get("repos/%s/pulls/%d" % (args.repo, number))
            if pr.get("state") != "open" or pr["head"]["sha"] != item["head"]:
                log("pull request %d changed since it was read: no comment" % number)
                continue
            body = render(item)
            old = bot_comment(args.repo, number)
            if old is not None and old["body"] == body:
                log("pull request %d: the comment is up to date" % number)
            elif args.dry_run:
                log("pull request %d: would %s this comment" % (number, "update" if old else "post"))
                print(body)
            elif old is not None:
                gh(["-X", "PATCH", "repos/%s/issues/comments/%d" % (args.repo, old["id"])], body={"body": body})
                log("pull request %d: comment updated" % number)
            else:
                gh(["-X", "POST", "repos/%s/issues/%d/comments" % (args.repo, number)], body={"body": body})
                log("pull request %d: comment posted" % number)
        except (BotError, KeyError, TypeError) as error:
            failed += 1
            log("pull request %d: %s" % (number, ascii_text(str(error) or type(error).__name__, 300)))
    return 1 if failed else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description="The read-only bot of the package index.")
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("validate")
    p.add_argument("--repo", required=True)
    p.add_argument("--index", required=True)
    p.add_argument("--max-prs", type=int, default=MOST_PRS, help="pull requests read in one run")
    p.add_argument("--deadline", type=int, default=DEADLINE, help="seconds the run may take")
    p.add_argument("--now", help="the time of the run as 2026-12-20T12:00:00Z (for tests)")
    p = sub.add_parser("comment")
    p.add_argument("--repo", required=True)
    p.add_argument("--dry-run", action="store_true")
    args = parser.parse_args(argv)
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", args.repo):
        parser.error("--repo is OWNER/NAME")
    try:
        return cmd_validate(args) if args.command == "validate" else cmd_comment(args)
    except BotError as error:
        log("stopped: %s" % ascii_text(str(error), 300))
        return 1


if __name__ == "__main__":
    sys.exit(main())
