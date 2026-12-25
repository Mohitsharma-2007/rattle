"""Tests for crate_index_bot.py, the read-only bot of the package index.

The unit tests cover the small pieces (text from strangers, the shape of verdicts, the trees). The end-to-end tests run the
real bot, the real validator and real git against a throwaway repository, with a stand-in `gh` that serves pull requests,
reviews and comments from a file and records what the bot posts. One case per way the bot can be wrong: a pull request
that is good, one that edits a workflow, one that changes a past line, one that adds two files, one with a link or a
submodule, one whose text tries to break out of the comment, one that fell behind main, one that conflicts, one that
moved while it was read, and the rules of the account (new names in 24 hours, approvals).
"""
import contextlib
import io
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))

import crate_index as V  # noqa: E402
import crate_index_bot as B  # noqa: E402

VECTORS = SCRIPTS / "crate_index_vectors" / "valid"
BOT = SCRIPTS / "crate_index_bot.py"
REPO = "openrattleorg/crates-index"
NOW = "2026-12-20T12:00:00Z"
AUTHOR = 1000001  # the owner of `http` in the vectors
OTHER = 2000002

FAKE_GH = r'''#!/usr/bin/env python3
import json, os, re, sys
data_file = os.environ["FAKE_GH_DATA"]
data = json.load(open(data_file))
args = sys.argv[1:]
assert args[0] == "api", args
method, path, fields, body = "GET", None, {}, None
i = 1
while i < len(args):
    if args[i] == "-X":
        method = args[i + 1]; i += 2
    elif args[i] == "-f":
        k, v = args[i + 1].split("=", 1); fields[k] = v; i += 2
    elif args[i] == "--input":
        body = json.load(sys.stdin); i += 2
    else:
        path = args[i]; i += 1
data.setdefault("calls", []).append([method, path, fields])
def page(items):
    n, per = int(fields.get("page", 1)), int(fields.get("per_page", 30))
    return items[(n - 1) * per:n * per]
def out(value):
    json.dump(value, open(data_file, "w")); print(json.dumps(value) if value is not None else "")
def done(value):
    json.dump(data, open(data_file, "w")); print(json.dumps(value))
    sys.exit(0)
m = re.fullmatch(r"repos/[^/]+/[^/]+/(.*)", path)
rest = m.group(1) if m else path
if method == "GET" and rest == "pulls":
    items = [p for p in data["pulls"] if p["state"] == fields.get("state", "open")]
    if fields.get("sort") == "updated":
        items.sort(key=lambda p: p["updated_at"], reverse=fields.get("direction") == "desc")
    else:
        items.sort(key=lambda p: p["number"])
    done(page(items))
m = re.fullmatch(r"pulls/(\d+)", rest)
if method == "GET" and m:
    done([p for p in data["pulls"] if p["number"] == int(m.group(1))][0])
m = re.fullmatch(r"pulls/(\d+)/(reviews|files)", rest)
if method == "GET" and m:
    done(page(data[m.group(2)].get(m.group(1), [])))
m = re.fullmatch(r"issues/(\d+)/comments", rest)
if method == "GET" and m:
    done(page(data["comments"].get(m.group(1), [])))
if method == "POST" and m:
    data["next_id"] = data.get("next_id", 100) + 1
    c = {"id": data["next_id"], "body": body["body"], "user": {"login": "github-actions[bot]", "type": "Bot", "id": 41898282}}
    data["comments"].setdefault(m.group(1), []).append(c)
    done(c)
m = re.fullmatch(r"issues/comments/(\d+)", rest)
if method == "PATCH" and m:
    for cs in data["comments"].values():
        for c in cs:
            if c["id"] == int(m.group(1)):
                c["body"] = body["body"]; done(c)
sys.stderr.write("fake gh: no route for %s %s\n" % (method, path)); sys.exit(1)
'''


def run(cwd, *args, env=None, data=None):
    full = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t",
                GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)
    full.update(env or {})
    return subprocess.run(args, cwd=cwd, check=True, capture_output=True, env=full, input=data).stdout


def git(cwd, *args, **kw):
    return run(cwd, "git", *args, **kw)


def vector_files():
    return {str(p.relative_to(VECTORS)).replace(os.sep, "/"): p.read_bytes() for p in sorted(VECTORS.rglob("*")) if p.is_file()}


class World:
    """A remote index repository on disk (`origin`, with main and pull request refs), a checkout of it, a fake `gh`."""

    def __init__(self, root):
        self.root = Path(root)
        self.origin = self.root / "origin"
        self.checkout = self.root / "checkout"
        self.bin = self.root / "bin"
        self.data = self.root / "gh.json"
        self.bin.mkdir()
        (self.bin / "gh").write_text(FAKE_GH)
        (self.bin / "gh").chmod(0o755)
        self.origin.mkdir()
        git(self.origin, "init", "-q", "-b", "main")
        git(self.origin, "config", "uploadpack.allowFilter", "true")  # as GitHub's servers have it
        git(self.origin, "config", "uploadpack.allowAnySHA1InWant", "true")
        self.write_tree(self.origin, vector_files())
        git(self.origin, "add", "-A")
        git(self.origin, "commit", "-q", "-m", "index")
        self.state = {"pulls": [], "reviews": {}, "files": {}, "comments": {}}
        self.save()

    def write_tree(self, folder, files):
        for path, content in files.items():
            full = Path(folder, *path.split("/"))
            if content is None:
                full.unlink()
                continue
            full.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(content, tuple):  # ("link", target) or ("exec", bytes)
                if content[0] == "link":
                    if full.exists() or full.is_symlink():
                        full.unlink()
                    os.symlink(content[1], full)
                else:
                    full.write_bytes(content[1])
                    full.chmod(0o755)
            else:
                full.write_bytes(content)

    def save(self):
        self.data.write_text(json.dumps(self.state))

    def load(self):
        self.state = json.loads(self.data.read_text())

    def main_commit(self, files, message="main moves"):
        git(self.origin, "checkout", "-q", "main")
        self.write_tree(self.origin, files)
        git(self.origin, "add", "-A")
        git(self.origin, "commit", "-q", "-m", message)

    def pull(self, number, files, *, author=AUTHOR, login="someone", labels=(), base="main", state="open", orphan=False, gitlink=None,
             fork_point="main", updated=NOW, raw=None):
        """A branch from `fork_point` with `files` applied, as pull request `number`."""
        git(self.origin, "checkout", "-q", "-B", "pr%d" % number, fork_point)
        if orphan:
            git(self.origin, "checkout", "-q", "--orphan", "orphan%d" % number)
            git(self.origin, "rm", "-rq", "--cached", ".")
        self.write_tree(self.origin, files)
        git(self.origin, "add", "-A")
        for path, content in (raw or {}).items():  # entries that no file system would take: through the index only
            git(self.origin, "rm", "-rq", "--cached", "--ignore-unmatch", path)
            if content is not None:
                oid = git(self.origin, "hash-object", "-w", "--stdin", data=content).decode().strip()
                git(self.origin, "update-index", "--add", "--replace", "--cacheinfo", "100644,%s,%s" % (oid, path))
        if gitlink:
            git(self.origin, "update-index", "--add", "--cacheinfo", "160000,%s,%s" % (gitlink[1], gitlink[0]))
        git(self.origin, "commit", "-q", "--allow-empty", "-m", "pr %d" % number)
        sha = git(self.origin, "rev-parse", "HEAD").decode().strip()
        git(self.origin, "update-ref", "refs/pull/%d/head" % number, sha)
        git(self.origin, "checkout", "-q", "-f", "main")
        git(self.origin, "reset", "-q", "--hard", "main")
        git(self.origin, "branch", "-q", "-D", "pr%d" % number)  # only refs/pull/N/head holds it, as on GitHub
        if orphan:
            git(self.origin, "branch", "-q", "-D", "orphan%d" % number)
        self.state["pulls"].append({
            "number": number, "state": state, "labels": [{"name": n} for n in labels], "base": {"ref": base, "repo": {"full_name": REPO}},
            "head": {"sha": sha}, "user": {"id": author, "login": login}, "updated_at": updated, "merged_at": None})
        self.save()
        return sha

    def merged(self, number, author, when, added=("packages/zz/zzz.json",)):
        """An earlier pull request of `author`, merged at `when`, that added files."""
        self.state["pulls"].append({
            "number": number, "state": "closed", "labels": [], "base": {"ref": "main", "repo": {"full_name": REPO}}, "head": {"sha": "0" * 40},
            "user": {"id": author, "login": "x"}, "updated_at": when, "merged_at": when})
        self.state["files"][str(number)] = [{"filename": f, "status": "added"} for f in added]
        self.save()

    def clone(self):
        if self.checkout.exists():
            shutil.rmtree(self.checkout, onerror=lambda f, p, e: (os.chmod(p, stat.S_IWRITE), f(p)))
        git(self.root, "clone", "-q", "--no-local", str(self.origin), str(self.checkout))  # as a download, not as links

    def env(self, **more):
        env = dict(os.environ, PATH=str(self.bin) + os.pathsep + os.environ["PATH"], FAKE_GH_DATA=str(self.data), GH_TOKEN="secret-token",
                   GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)
        env.update(more)
        return env

    def validate(self, *extra):
        """Run the bot's job 1. Returns (verdicts by pull request number, errors, log)."""
        self.clone()
        out = self.root / "out.txt"
        out.write_text("")
        done = subprocess.run([sys.executable, "-B", str(BOT), "validate", "--repo", REPO, "--index", str(self.checkout), "--now", NOW, *extra],
                              capture_output=True, env=self.env(GITHUB_OUTPUT=str(out)))
        text = done.stdout.decode() + done.stderr.decode()
        assert done.returncode == 0, text
        lines = dict(line.split("=", 1) for line in out.read_text().splitlines())
        verdicts = {v["pr"]: v for v in json.loads(lines["verdicts"])}
        return verdicts, int(lines["errors"]), text

    def comment(self, verdicts, *extra):
        done = subprocess.run([sys.executable, "-B", str(BOT), "comment", "--repo", REPO, *extra], capture_output=True,
                              env=self.env(CARGO_RATTLE_VERDICTS=json.dumps(list(verdicts.values()))))
        self.load()
        return done.returncode, done.stdout.decode() + done.stderr.decode()


def line(vers, sha="2d8d4cbcf54706f73b19de2cd9d26c9d427e01355ece7bc15af6aaf5908a96f9", **more):
    record = {"t": "version", "vers": vers, "url": "https://github.com/someone/http/releases/download/v%s/http-%s.zip" % (vers, vers),
              "sha256": sha, "size": 48500, "crates": ["http"], "requires": {"ascii": "0.2.0"}, "description": "An HTTP/1.1 parser",
              "license": "Apache-2.0"}
    record.update(more)
    return (json.dumps(record, separators=(",", ":")) + "\n").encode()


HTTP = "packages/ht/http.json"


def appended(extra):
    return {HTTP: vector_files()[HTTP] + extra}


NEW_PACKAGE = (b'{"t":"owners","github":[{"id":1000001,"login":"someone"}]}\n'
               + line("0.1.0").replace(b'"http"', b'"parser"').replace(b"http-0.1.0", b"parser-0.1.0").replace(b"someone/http", b"someone/parser"))


class Pieces(unittest.TestCase):
    def test_text_of_strangers_is_plain_ascii_without_backtick_or_at(self):
        text = B.ascii_text("a`b@c\nd\u202ee\x1b[31m\u00e9" + "x" * 1000)
        self.assertNotIn("`", text)
        self.assertNotIn("@", text)
        self.assertTrue(all(" " <= c <= "~" for c in text))
        self.assertLessEqual(len(text), B.MOST_DETAIL)
        self.assertIn("a'b", text)

    def test_every_log_line_starts_with_bot(self):
        # A stranger's text must not begin a line, where `::error::` or `::add-mask::` would be read as a command.
        import io
        from contextlib import redirect_stdout
        out = io.StringIO()
        with redirect_stdout(out):
            B.log("::add-mask::x\n::error::y")
        self.assertTrue(all(line.startswith("bot: ") for line in out.getvalue().splitlines()))
        self.assertEqual(len(out.getvalue().splitlines()), 1)

    def test_the_validator_gets_no_token(self):
        os.environ["GH_TOKEN"] = "secret"
        os.environ["GITHUB_TOKEN"] = "secret"
        try:
            env = B.scrubbed_env()
        finally:
            del os.environ["GH_TOKEN"], os.environ["GITHUB_TOKEN"]
        self.assertEqual(sorted(env), ["LC_ALL", "PATH", "PYTHONDONTWRITEBYTECODE"])

    def test_git_gets_no_token(self):
        os.environ["GH_TOKEN"] = "secret"
        try:
            env = B.git_env()
        finally:
            del os.environ["GH_TOKEN"]
        self.assertNotIn("GH_TOKEN", env)
        self.assertEqual(env["GIT_TERMINAL_PROMPT"], "0")

    def test_constants_agree_with_the_validator(self):
        self.assertEqual(B.MOST_BLOB, V.MOST_FILE + 1)
        for code in ("tree-special", "path-form", "change-count"):  # the codes the bot writes itself
            self.assertIn(code, V.CODES)
        for _, (rule, _, _) in V.CODES.items():
            self.assertTrue(rule in B.RULES or rule == "build", rule)

    def test_safe_path(self):
        for bad in ("", "/x", "a//b", "a/../b", "./a", "a/.git/x", ".GIT/x", "a\\b", "a/\0"):
            self.assertFalse(B.safe_path(bad), bad)
        for good in ("packages/ht/http.json", "a", ".nojekyll", ".github/workflows/x.yml", "a" * 255, "\u00e4" * 127):
            self.assertTrue(B.safe_path(good), good)
        for long in ("a" * 256, "\u00e4" * 128, "/".join(["abcdefghij"] * 100)):  # a name or a path a file system refuses
            self.assertFalse(B.safe_path(long), long[:20])

    def good(self, **more):
        item = {"pr": 7, "head": "a" * 40, "status": "ok", "code": "", "rule": "", "detail": "fine"}
        item.update(more)
        return item

    def test_verdicts_are_checked_strictly(self):
        B.parse_verdicts(json.dumps([self.good()]))
        for bad in ({"pr": "7"}, {"pr": 0}, {"head": "A" * 40}, {"head": "a" * 39}, {"status": "merge"}, {"code": "A b"}, {"code": "x" * 41},
                    {"rule": "V9"}, {"detail": 5}, {"detail": "x" * 2001}, {"extra": 1}):
            with self.assertRaises(B.BotError, msg=str(bad)):
                B.parse_verdicts(json.dumps([self.good(**bad)]))
        with self.assertRaises(B.BotError):
            B.parse_verdicts(json.dumps([self.good(), self.good()]))  # one pull request twice
        with self.assertRaises(B.BotError):
            B.parse_verdicts("{")
        with self.assertRaises(B.BotError):
            B.parse_verdicts(json.dumps([self.good(pr=n + 1) for n in range(B.MOST_VERDICTS + 1)]))
        self.assertEqual(B.parse_verdicts(""), [])

    def test_the_comment_holds_a_stranger_only_inside_one_fence(self):
        nasty = "```\n@everyone [x](http://evil) <img src=x onerror=1> ```` \u202e"
        body = B.render(self.good(status="refuse", code="vers-form", rule="V1", detail=nasty))
        self.assertEqual(sum(1 for l in body.splitlines() if l.startswith("```")), 2)
        self.assertNotIn("@", body)
        inside = body.split("```\n")[1]
        self.assertNotIn("`", inside)
        self.assertTrue(body.startswith(B.MARKER))
        self.assertIn("refuse vers-form (V1)", body)
        self.assertTrue(all(" " <= c <= "~" or c == "\n" for c in body))

    def test_a_passing_comment_says_in_its_first_line_what_was_not_checked(self):
        """A maintainer who reads only the bold line must not read a pass of the whole index rule set."""
        body = B.render(self.good(status="ok", code="", rule=""))
        first = body.splitlines()[1]
        self.assertIn("V1 to V3", first)
        self.assertIn("archive is not checked", first)

    def test_a_tree_written_by_links_equals_one_written_whole(self):
        with tempfile.TemporaryDirectory() as tmp:
            world = World(tmp)
            world.pull(1, appended(line("0.1.2")))
            world.pull(2, {"packages/ab/abc.json": NEW_PACKAGE, "reserved.txt": None, "README.md": b"x\n"})
            world.clone()
            git(world.checkout, "fetch", "-q", "origin", "+refs/pull/*/head:refs/pr/*")
            blobs = B.Blobs(str(world.checkout))
            main = git(world.checkout, "rev-parse", "HEAD^{tree}").decode().strip()
            base = Path(tmp, "base")
            base.mkdir()
            B.materialize(str(world.checkout), main, str(base), blobs)
            for number in (1, 2):
                tree = git(world.checkout, "rev-parse", "refs/pr/%d^{tree}" % number).decode().strip()
                whole, linked = Path(tmp, "whole%d" % number), Path(tmp, "linked%d" % number)
                whole.mkdir()
                B.materialize(str(world.checkout), tree, str(whole), blobs)
                B.link_tree(str(base), str(linked))
                B.apply_changes(str(linked), B.diff_tree(str(world.checkout), main, tree), blobs)

                def snapshot(root):
                    return {str(p.relative_to(root)): p.read_bytes() for p in sorted(root.rglob("*")) if p.is_file()}
                self.assertEqual(snapshot(whole), snapshot(linked))
            self.assertEqual(snapshot(base), vector_files() | {}, "writing the new trees changed the old one")
            blobs.close()


class RemovalsStayInTheTree(unittest.TestCase):
    def test_a_folder_that_becomes_a_link_leaves_the_old_tree_whole(self):
        class Blobs:
            def read(self, oid):
                return b"../../old/packages/ht"

        with tempfile.TemporaryDirectory() as tmp:
            old, new = os.path.join(tmp, "old"), os.path.join(tmp, "new")
            os.makedirs(os.path.join(old, "packages", "ht"))
            Path(old, "packages", "ht", "http.json").write_text("{}")
            B.link_tree(old, new)
            B.apply_changes(new, [("A", "000000", "120000", "0" * 40, "packages/ht"),
                                  ("D", "100644", "000000", "0" * 40, "packages/ht/http.json")], Blobs())
            self.assertTrue(os.path.exists(os.path.join(old, "packages", "ht", "http.json")))


class EndToEnd(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.world = World(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def verdict_of(self, number, **expect):
        verdicts, errors, text = self.world.validate()
        self.assertEqual(errors, 0, text)
        found = verdicts[number]
        for key, value in expect.items():
            self.assertEqual(found[key], value, "%s: %r\n%s" % (key, found, text))
        return found

    def test_a_good_version_passes(self):
        self.world.pull(1, appended(line("0.1.2")))
        self.verdict_of(1, status="ok")

    def test_a_good_new_package_passes(self):
        self.world.pull(1, {"packages/pa/parser.json": NEW_PACKAGE})
        self.verdict_of(1, status="ok")

    def test_a_workflow_edit_is_refused(self):
        self.world.pull(1, {".github/workflows/validate.yml": b"on: push\n"})
        self.verdict_of(1, status="refuse", code="path-form", rule="V1")

    def test_a_workflow_edit_beside_a_good_line_is_refused(self):
        self.world.pull(1, appended(line("0.1.2")) | {".github/workflows/validate.yml": b"on: push\n"})
        self.verdict_of(1, status="refuse", code="change-count")

    def test_a_changed_past_line_is_refused(self):
        old = vector_files()[HTTP]
        self.world.pull(1, {HTTP: old.replace(b"An HTTP/1.1 parser", b"An HTTP/1.1 parsex", 1)})
        self.verdict_of(1, status="refuse", code="not-append")

    def test_a_malformed_hash_is_refused(self):
        self.world.pull(1, appended(line("0.1.2", sha="2D8D" + "0" * 60)))
        self.verdict_of(1, status="refuse", code="sha256-form")

    def test_a_wrong_but_well_formed_hash_passes_until_the_download_is_checked(self):
        # V4 is not in the validator yet: a hash that no archive has looks right. This is why the comment says that a
        # maintainer checks it by hand. The test fails the day the bot checks it, and then says so in the comment.
        self.world.pull(1, appended(line("0.1.2", sha="0" * 64)))
        found = self.verdict_of(1, status="ok")
        self.assertIn("V4 to V7", B.render(found))

    def test_two_files_are_refused(self):
        self.world.pull(1, appended(line("0.1.2")) | {"packages/pa/parser.json": NEW_PACKAGE})
        self.verdict_of(1, status="refuse", code="change-count")

    def test_a_link_is_refused_by_the_validator(self):
        self.world.pull(1, {"packages/pa/parser.json": ("link", "../../reserved.txt")})
        self.verdict_of(1, status="refuse", code="tree-special")

    def test_a_submodule_is_refused(self):
        self.world.pull(1, {}, gitlink=("sub", "1" * 40))
        self.verdict_of(1, status="refuse", code="tree-special", rule="V1")

    def test_the_executable_bit_alone_is_refused(self):
        self.world.pull(1, {HTTP: ("exec", vector_files()[HTTP])})
        self.verdict_of(1, status="refuse", code="file-mode")

    def test_a_huge_file_is_refused_without_reading_it_all(self):
        self.world.pull(1, appended(b"x" * (3 << 20)))
        self.verdict_of(1, status="refuse", code="file-size")

    def test_a_file_larger_than_a_package_file_may_be_is_not_even_downloaded(self):
        self.world.pull(1, appended(b"x" * (3 << 20)))
        self.verdict_of(1, status="refuse", code="file-size")
        missing = git(self.world.checkout, "rev-list", "--objects", "--missing=print", "refs/crates/pr-1").decode()
        self.assertEqual(len([line_ for line_ in missing.splitlines() if line_.startswith("?")]), 1, missing)

    def test_many_changed_files_are_refused(self):
        self.world.pull(1, {"docs/f%d.md" % n: b"x\n" for n in range(B.MOST_CHANGED + 1)})
        self.verdict_of(1, status="refuse", code="change-count")

    def test_a_branch_that_fell_behind_main_is_checked_as_its_own_change(self):
        # Another package was merged after this branch began. Compared as trees, this pull request would "change" two files.
        self.world.pull(1, appended(line("0.1.2")))
        self.world.main_commit({"packages/pa/parser.json": NEW_PACKAGE})
        self.verdict_of(1, status="ok")

    def test_a_conflict_is_said(self):
        self.world.pull(1, appended(line("0.1.2")))
        self.world.main_commit(appended(line("0.1.3")))
        self.verdict_of(1, status="refuse", code="merge-conflict", rule="bot")

    def test_a_branch_with_no_common_history_is_said(self):
        self.world.pull(1, vector_files(), orphan=True)
        self.verdict_of(1, status="refuse", code="unrelated-history", rule="bot")

    def test_text_that_tries_to_break_the_comment_stays_in_the_fence(self):
        nasty = '1.0.0```\n@everyone [click](http://evil) </details> <!-- x -->'
        self.world.pull(1, appended(line(nasty)), login="someone")
        self.world.pull(2, {"packages/ht/we```@x.json": b"x\n"})
        verdicts, errors, text = self.world.validate()
        self.assertEqual(errors, 0, text)
        for number in (1, 2):
            self.assertEqual(verdicts[number]["status"], "refuse")
        code, text = self.world.comment(verdicts)
        self.assertEqual(code, 0, text)
        for number in ("1", "2"):
            [comment] = self.world.state["comments"][number]
            body = comment["body"]
            self.assertEqual(sum(1 for l in body.splitlines() if l.startswith("```")), 2, body)
            self.assertNotIn("@", body)
            self.assertNotIn("<!-- x", body)
            self.assertNotIn("`", body.split("```\n")[1])

    def test_a_pull_request_that_moved_is_not_judged_on_the_old_commit(self):
        self.world.pull(1, appended(line("0.1.2")))
        self.world.state["pulls"][0]["head"]["sha"] = "f" * 40  # the API names another commit than git has
        self.world.save()
        verdicts, errors, text = self.world.validate()
        self.assertEqual((verdicts, errors), ({}, 0), text)  # not the pull request's fault, and not an error of the run
        self.assertIn("moved while it was read", text)

    def test_pull_requests_that_are_not_ours_to_read_are_skipped(self):
        self.world.pull(1, appended(line("0.1.2")), labels=["hold"])
        self.world.pull(2, appended(line("0.1.2")), base="other")
        self.world.pull(3, appended(line("0.1.2")))
        verdicts, errors, text = self.world.validate()
        self.assertEqual((sorted(verdicts), errors), ([3], 0), text)

    def test_one_broken_pull_request_does_not_stop_the_others(self):
        self.world.pull(1, appended(line("0.1.2")))
        git(self.world.origin, "update-ref", "-d", "refs/pull/1/head")  # GitHub has no such ref: a fault of GitHub
        self.world.pull(2, appended(line("0.1.2")))
        self.world.save()
        verdicts, errors, _ = self.world.validate()
        self.assertEqual((sorted(verdicts), errors), ([2], 1))

    def test_an_index_that_is_not_valid_at_main_is_reported_and_judges_nothing(self):
        self.world.main_commit({HTTP: vector_files()[HTTP] + b"not json\n"})
        self.world.pull(1, {"README.md": b"x\n"}, fork_point="main")
        verdicts, errors, text = self.world.validate()
        self.assertEqual((verdicts, errors), ({}, 1), text)

    def test_the_fourth_new_name_in_24_hours_is_refused(self):
        for n, when in enumerate(("2026-12-20T08:00:00Z", "2026-12-19T13:00:00Z", "2026-12-19T12:30:00Z"), start=10):
            self.world.merged(n, AUTHOR, when)
        self.world.pull(1, {"packages/pa/parser.json": NEW_PACKAGE})
        self.verdict_of(1, status="refuse", code="name-rate")

    def test_what_is_not_this_accounts_new_name_in_24_hours_is_not_counted(self):
        self.world.merged(10, AUTHOR, "2026-12-20T08:00:00Z")
        self.world.merged(20, AUTHOR, "2026-12-19T11:59:59Z")  # just outside the 24 hours
        self.world.merged(21, OTHER, "2026-12-20T08:00:00Z")  # another account
        self.world.merged(22, AUTHOR, "2026-12-20T08:00:00Z", added=())  # added nothing
        self.world.merged(23, AUTHOR, "2026-12-20T08:00:00Z", added=("packages/zz/zzz.json", "docs/x.md"))  # one name, and a file that is no name
        self.world.pull(1, {"packages/pa/parser.json": NEW_PACKAGE})
        self.verdict_of(1, status="ok")  # only 10 and 23 count, each for one name: a third would refuse

    def owners_change(self, **more):
        both = b'{"t":"owners","github":[{"id":1000001,"login":"someone"},{"id":2000002,"login":"newcomer"}]}\n'
        return self.world.pull(1, appended(both), **more)

    def test_a_new_owner_who_has_not_approved_waits_for_a_maintainer(self):
        self.owners_change()
        self.verdict_of(1, status="hold", code="owners-approval")

    def test_a_new_owner_who_approved_this_commit_passes_and_one_who_approved_an_older_one_does_not(self):
        sha = self.owners_change()
        self.world.state["reviews"]["1"] = [{"user": {"id": OTHER, "login": "newcomer"}, "state": "APPROVED", "commit_id": sha}]
        self.world.save()
        self.verdict_of(1, status="ok")
        self.world.state["reviews"]["1"] = [{"user": {"id": OTHER, "login": "newcomer"}, "state": "APPROVED", "commit_id": "e" * 40}]
        self.world.save()
        self.verdict_of(1, status="hold")
        self.world.state["reviews"]["1"] = [{"user": {"id": OTHER, "login": "newcomer"}, "state": "APPROVED", "commit_id": sha},
                                            {"user": {"id": OTHER, "login": "newcomer"}, "state": "CHANGES_REQUESTED", "commit_id": sha}]
        self.world.save()
        self.verdict_of(1, status="hold")  # the latest review of the account counts

    def test_the_login_of_an_added_owner_is_the_one_that_github_gave_the_approver(self):
        sha = self.owners_change()  # adds 2000002 as "newcomer"
        self.world.state["reviews"]["1"] = [{"user": {"id": OTHER, "login": "someoneelse"}, "state": "APPROVED", "commit_id": sha}]
        self.world.save()
        self.verdict_of(1, status="refuse", code="login-github")
        self.world.state["reviews"]["1"] = [{"user": {"id": OTHER}, "state": "APPROVED", "commit_id": sha}]
        self.world.save()
        self.verdict_of(1, status="refuse", code="login-github")  # no login in the review: nothing to hold it to

    def test_a_version_at_a_host_that_is_not_in_hosts_txt_is_refused_as_v4(self):
        self.world.pull(1, appended(line("0.1.2", url="https://example.org/http-0.1.2.zip")))
        self.verdict_of(1, status="refuse", code="url-host", rule="V4")

    def test_a_version_that_asks_for_a_package_that_is_not_there_is_refused(self):
        self.world.pull(1, appended(line("0.1.2", requires={"zlib": "1.0.0"})))
        self.verdict_of(1, status="refuse", code="requires-unknown", rule="V3")

    def test_the_older_open_pull_requests_of_the_account_count_for_its_new_names(self):
        """Merged ones were all that counted: four pull requests opened in one window each saw only the merged ones."""
        self.world.merged(10, AUTHOR, "2026-12-20T08:00:00Z")
        for number in (1, 2, 3):
            self.world.pull(number, {"packages/p%d/p%dname.json" % (number, number): NEW_PACKAGE
                                     .replace(b"parser", b"p%dname" % number)})
            self.world.state["files"][str(number)] = [{"filename": "packages/p%d/p%dname.json" % (number, number), "status": "added"}]
        self.world.save()
        verdicts, errors, text = self.world.validate()
        self.assertEqual(errors, 0, text)
        # 1 sees one merged name: ok. 2 sees that and the open 1: two. 3 sees the merged one and the open 1 and 2: three, so it is refused.
        self.assertEqual([verdicts[n]["status"] for n in (1, 2, 3)], ["ok", "ok", "refuse"], text)
        self.assertEqual(verdicts[3]["code"], "name-rate")

    def test_the_open_pull_requests_of_another_account_and_the_newer_ones_do_not_count(self):
        self.world.merged(11, AUTHOR, "2026-12-20T08:00:00Z")
        self.world.merged(12, AUTHOR, "2026-12-20T08:00:00Z")
        self.world.pull(5, {"packages/pq/pqname.json": NEW_PACKAGE.replace(b"parser", b"pqname")}, author=OTHER)  # not a good pull request, and open
        self.world.state["files"]["5"] = [{"filename": "packages/pq/pqname.json", "status": "added"}]
        self.world.pull(7, {"packages/pa/parser.json": NEW_PACKAGE})
        self.world.state["files"]["7"] = [{"filename": "packages/pa/parser.json", "status": "added"}]
        self.world.pull(8, {"packages/p8/p8name.json": NEW_PACKAGE.replace(b"parser", b"p8name")})
        self.world.state["files"]["8"] = [{"filename": "packages/p8/p8name.json", "status": "added"}]
        self.world.save()
        verdicts, errors, text = self.world.validate()
        # 7 sees two merged names of AUTHOR. The open 5 is OTHER's and the open 8 is newer, so neither counts: a third is allowed.
        self.assertEqual((errors, verdicts[7]["status"]), (0, "ok"), text)
        self.assertEqual((verdicts[8]["status"], verdicts[8]["code"]), ("refuse", "name-rate"), text)  # 8 sees the merged two and the open 7

    def test_a_stranger_cannot_add_a_version_to_a_package_it_does_not_own(self):
        self.world.pull(1, appended(line("0.1.2")), author=OTHER, login="newcomer")
        self.verdict_of(1, status="refuse", code="owner-author")

    def test_a_list_that_may_be_longer_than_what_was_read_is_an_error(self):
        full = [{"id": n} for n in range(100)]
        real = B.get
        B.get = lambda path, **query: full
        try:
            with self.assertRaises(B.BotError):
                list(B.pages("repos/x/y/pulls", limit=2))
            self.assertEqual(len(list(B.pages("repos/x/y/pulls", limit=2, strict=False))), 200)
        finally:
            B.get = real

    def test_many_changed_files_are_refused_by_the_bot_before_it_reads_them(self):
        self.world.pull(1, {"docs/f%d.md" % n: b"x\n" for n in range(B.MOST_CHANGED + 1)})
        found = self.verdict_of(1, status="refuse", code="change-count", rule="V1")
        self.assertNotIn("docs/f", found["detail"])  # the validator's own reason names files; the bot's does not

    def test_a_big_file_is_cut_while_it_is_read(self):
        self.world.pull(1, appended(b"x" * (3 << 20)))
        self.world.clone()
        git(self.world.checkout, "fetch", "-q", "origin", "+refs/pull/1/head:refs/pr/1")
        blobs = B.Blobs(str(self.world.checkout))
        oid = git(self.world.checkout, "rev-parse", "refs/pr/1:" + HTTP).decode().strip()
        self.assertEqual(len(blobs.read(oid)), B.MOST_BLOB)
        small = git(self.world.checkout, "rev-parse", "HEAD:reserved.txt").decode().strip()
        self.assertEqual(blobs.read(small), vector_files()["reserved.txt"])  # and the next read is still in step
        blobs.close()

    def test_a_verdict_whose_exit_code_disagrees_with_its_status_is_not_believed(self):
        for code, out in ((1, '{"status":"ok","code":"","rule":"","detail":"x"}'), (0, '{"status":"refuse","code":"x","rule":"V1","detail":"x"}'),
                          (0, "not json"), (3, ""), (4, "")):
            fake = Path(self.tmp.name, "v.py")
            fake.write_text("import sys\nprint(%r)\nsys.exit(%d)\n" % (out, code))
            with self.assertRaises(B.BotError, msg=(code, out)):
                B.run_validator(str(fake), ["lint", "x"])
        fake.write_text("print('{\"status\":\"ok\",\"code\":\"\",\"rule\":\"\",\"detail\":\"x\"}')\n")
        self.assertEqual(B.run_validator(str(fake), ["lint", "x"])["status"], "ok")

    def test_the_pull_requests_updated_last_are_read_first_and_the_others_are_named(self):
        for number in range(1, 5):  # old ones that stay refused: they must not keep a new one out
            self.world.pull(number, {".github/x.yml": b"x\n"}, updated="2026-12-01T00:00:0%dZ" % number)
        self.world.pull(5, appended(line("0.1.2")), updated="2026-12-20T11:00:00Z")
        verdicts, errors, text = self.world.validate("--max-prs", "2")
        self.assertEqual((sorted(verdicts), errors), ([4, 5], 0), text)
        self.assertIn("not 3, 2, 1", text)

    def test_a_name_too_long_for_a_file_system_is_a_refusal_not_an_error(self):
        self.world.pull(1, {}, raw={"packages/ht/" + "a" * 300 + ".json": b"x\n"})
        self.verdict_of(1, status="refuse", code="path-form")
        self.world.pull(2, {}, raw={"/".join(["abcdefghij"] * 120): b"x\n"})
        self.verdict_of(2, status="refuse", code="path-form")

    # For these three the trees must be built (the validator then says two files changed); a bot that could not build
    # them would say `path-form`, or end in an error of the run.
    def test_a_file_where_main_has_a_folder_is_a_verdict_not_an_error(self):
        self.world.pull(1, {}, raw={"packages": b"x\n"})  # the folder `packages` becomes a file
        self.verdict_of(1, status="refuse", code="change-count")

    def test_a_folder_where_main_has_a_file_is_a_verdict_not_an_error(self):
        self.world.pull(1, {}, raw={"reserved.txt": None, "reserved.txt/x.json": b"x\n"})
        self.verdict_of(1, status="refuse", code="change-count")
        self.world.pull(2, {}, raw={HTTP: None, "packages/ht": b"x\n"})  # the folder `ht` becomes a file
        self.verdict_of(2, status="refuse", code="change-count")

    def test_an_error_of_the_file_system_that_a_name_causes_is_a_refusal_and_any_other_is_not(self):
        import errno
        real = B.write_entry
        try:
            B.write_entry = lambda *a: (_ for _ in ()).throw(OSError(errno.ENAMETOOLONG, "too long"))
            blobs = type("Blobs", (), {"read": lambda self, oid: b"x"})()
            with self.assertRaises(B.TreeRefused) as caught:
                B.apply_changes(self.tmp.name, [("A", "000000", "100644", "0" * 40, "a/b")], blobs)
            self.assertEqual(caught.exception.code, "path-form")
            B.write_entry = lambda *a: (_ for _ in ()).throw(OSError(errno.ENOSPC, "disk full"))  # the runner's fault
            with self.assertRaises(OSError):
                B.apply_changes(self.tmp.name, [("A", "000000", "100644", "0" * 40, "a/b")], blobs)
        finally:
            B.write_entry = real

    def test_objects_that_git_refuses_to_fetch_hold_the_pull_request_and_are_no_error(self):
        self.world.pull(1, appended(line("0.1.2")))
        # a tree with a zero-padded file mode: a pushed object that git's fsck of a fetch refuses
        blob = git(self.world.origin, "rev-parse", "main:reserved.txt").decode().strip()
        raw = b"0100644 x\0" + bytes.fromhex(blob)
        tree = git(self.world.origin, "hash-object", "-w", "-t", "tree", "--literally", "--stdin", data=raw).decode().strip()
        commit = git(self.world.origin, "commit-tree", tree, "-p", "main", "-m", "bad").decode().strip()
        git(self.world.origin, "update-ref", "refs/pull/1/head", commit)
        self.world.state["pulls"][0]["head"]["sha"] = commit
        self.world.save()
        self.verdict_of(1, status="hold", code="unreadable", rule="bot")

    def test_too_many_reviews_to_read_hold_the_pull_request_and_are_no_error(self):
        self.owners_change()
        self.world.state["reviews"]["1"] = [{"user": {"id": 5000 + n}, "state": "COMMENTED", "commit_id": "0" * 40}
                                            for n in range(B.MOST_PAGES * 100 + 1)]
        self.world.save()
        self.verdict_of(1, status="hold", code="too-many-records", rule="bot")

    def test_a_run_that_is_out_of_time_names_what_it_did_not_read_and_is_no_error(self):
        self.world.pull(1, appended(line("0.1.2")))
        self.world.pull(2, appended(line("0.1.3")))
        verdicts, errors, text = self.world.validate("--deadline", "100")  # below the reserve: nothing is started
        self.assertEqual((verdicts, errors), ({}, 0), text)
        self.assertIn("not read in this run, left for the next: 1, 2", text)

    def test_the_budget_of_a_call_is_what_is_left_of_the_run(self):
        try:
            B._END = time.monotonic() + 5
            self.assertLessEqual(B.budget(300), 5)
            B._END = time.monotonic() - 50
            self.assertEqual(B.budget(300), 1)
            B._END = None
            self.assertEqual(B.budget(300), 300)
        finally:
            B._END = None

    def test_a_dead_blob_reader_is_replaced_and_does_not_fail_the_next_pull_request(self):
        self.world.pull(1, appended(line("0.1.2")), updated="2026-12-20T11:00:00Z")
        self.world.pull(2, appended(line("0.1.3")), updated="2026-12-20T10:00:00Z")
        self.world.clone()
        real = B.check_pull

        def first_kills_the_reader(repo_dir, repo, pr, main_oid, main_tree, main_dir, blobs, *rest):
            if pr["number"] == 1:
                blobs.process.kill()
                blobs.process.wait()
                blobs.read("0" * 40)  # a write to a dead process
            return real(repo_dir, repo, pr, main_oid, main_tree, main_dir, blobs, *rest)

        old = dict(os.environ)
        os.environ.update(self.world.env())
        out = self.world.root / "out2.txt"
        out.write_text("")
        os.environ["GITHUB_OUTPUT"] = str(out)
        B.check_pull = first_kills_the_reader
        try:
            args = B.argparse.Namespace(repo=REPO, index=str(self.world.checkout), now=NOW, max_prs=30, deadline=1500)
            with contextlib.redirect_stdout(io.StringIO()):
                B.cmd_validate(args)
        finally:
            B.check_pull = real
            os.environ.clear()
            os.environ.update(old)
        lines = dict(line_.split("=", 1) for line_ in out.read_text().splitlines())
        self.assertEqual({v["pr"] for v in json.loads(lines["verdicts"])}, {2}, lines)
        self.assertEqual(lines["errors"], "1")

    def test_a_blob_reader_that_got_a_bad_object_is_in_step_again(self):
        self.world.clone()
        blobs = B.Blobs(str(self.world.checkout))
        tree = git(self.world.checkout, "rev-parse", "HEAD^{tree}").decode().strip()
        with self.assertRaises(B.PullProblem):  # a folder is not a file
            blobs.read(tree)
        small = git(self.world.checkout, "rev-parse", "HEAD:reserved.txt").decode().strip()
        self.assertEqual(blobs.read(small), vector_files()["reserved.txt"])
        self.assertEqual(blobs.read("0" * 40), b"x" * B.MOST_BLOB)  # an object that was not downloaded is "too long"
        self.assertEqual(blobs.read(small), vector_files()["reserved.txt"])
        blobs.close()

    def test_the_validator_never_sees_the_token(self):
        # The bot runs with GH_TOKEN set (the fake gh does not need it); the validator is run with a scrubbed environment.
        self.world.pull(1, appended(line("0.1.2")))
        verdicts, errors, text = self.world.validate()
        self.assertNotIn("secret-token", text)
        self.assertNotIn("secret-token", json.dumps(verdicts))

    # The comment, job 2.

    def comments_of(self, number):
        return self.world.state["comments"].get(str(number), [])

    def test_a_comment_is_posted_once_and_not_again_while_nothing_changes(self):
        self.world.pull(1, appended(line("0.1.2")))
        verdicts, _, _ = self.world.validate()
        self.assertEqual(self.world.comment(verdicts)[0], 0)
        self.assertEqual(len(self.comments_of(1)), 1)
        self.assertEqual(self.world.comment(verdicts)[0], 0)
        self.assertEqual(len(self.comments_of(1)), 1)
        posts = [c for c in self.world.state["calls"] if c[0] in ("POST", "PATCH")]
        self.assertEqual(len(posts), 1)

    def test_a_new_commit_updates_the_comment_in_place(self):
        sha = self.world.pull(1, appended(line("0.1.2")))
        verdicts, _, _ = self.world.validate()
        self.world.comment(verdicts)
        other = line("0.1.2", sha="2D8D" + "0" * 60)
        self.world.state["pulls"] = []
        self.world.pull(1, appended(other))
        verdicts, _, _ = self.world.validate()
        self.assertNotEqual(verdicts[1]["head"], sha)
        self.world.comment(verdicts)
        [comment] = self.comments_of(1)
        self.assertIn("sha256-form", comment["body"])

    def test_a_forged_comment_with_the_marker_is_not_taken_for_the_bots_own(self):
        self.world.pull(1, appended(line("0.1.2")))
        self.world.state["comments"]["1"] = [{"id": 5, "body": B.MARKER + "head=x -->", "user": {"login": "mallory", "type": "User", "id": 9}}]
        self.world.save()
        verdicts, _, _ = self.world.validate()
        self.world.comment(verdicts)
        self.assertEqual(len(self.comments_of(1)), 2)
        self.assertEqual(self.comments_of(1)[0]["body"], B.MARKER + "head=x -->")  # untouched

    def test_a_verdict_for_a_commit_that_is_no_longer_the_head_is_not_posted(self):
        self.world.pull(1, appended(line("0.1.2")))
        verdicts, _, _ = self.world.validate()
        self.world.state["pulls"][0]["head"]["sha"] = "c" * 40  # pushed after job 1
        self.world.save()
        code, text = self.world.comment(verdicts)
        self.assertEqual(code, 0, text)
        self.assertEqual(self.comments_of(1), [])

    def test_a_pull_request_that_was_closed_meanwhile_gets_no_comment(self):
        self.world.pull(1, appended(line("0.1.2")))
        verdicts, _, _ = self.world.validate()
        self.world.state["pulls"][0]["state"] = "closed"
        self.world.save()
        self.world.comment(verdicts)
        self.assertEqual(self.comments_of(1), [])

    def test_dry_run_posts_nothing(self):
        self.world.pull(1, appended(line("0.1.2")))
        verdicts, _, _ = self.world.validate()
        code, text = self.world.comment(verdicts, "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("would post", text)
        self.assertEqual(self.comments_of(1), [])
        self.assertFalse([c for c in self.world.state["calls"] if c[0] in ("POST", "PATCH")])

    def test_a_malformed_verdict_list_posts_nothing_and_fails(self):
        self.world.pull(1, appended(line("0.1.2")))
        done = subprocess.run([sys.executable, "-B", str(BOT), "comment", "--repo", REPO], capture_output=True,
                              env=self.world.env(CARGO_RATTLE_VERDICTS='[{"pr":1}]'))
        self.assertEqual(done.returncode, 1)
        self.world.load()
        self.assertEqual(self.comments_of(1), [])

    def test_every_call_the_bot_makes_is_a_read_except_the_comment(self):
        self.world.pull(1, appended(line("0.1.2")))
        verdicts, _, _ = self.world.validate()
        self.world.load()
        self.assertEqual({c[0] for c in self.world.state["calls"]}, {"GET"})


if __name__ == "__main__":
    unittest.main()
