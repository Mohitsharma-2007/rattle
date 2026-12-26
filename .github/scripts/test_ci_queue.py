"""The queue of workflow runs stays bounded (#793).

Three parts: what ci_queue.py cancels, what a push to main is judged by, and
what the workflow files themselves must keep (their groups, their triggers,
the required check). The workflow tests fill in each concurrency group as
GitHub would for a given event, so they check what a group does, not how it
is spelled.
"""
import datetime as dt
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import automerge_gate as G
import ci_queue as Q

HERE = Path(__file__).resolve().parent
WORKFLOWS = HERE.parent / "workflows"
REPO = "o/r"
NOW = dt.datetime(2026, 12, 20, 16, 0, tzinfo=dt.timezone.utc)


# ---------- reading workflow files ----------

def workflow_texts():
    return {p.name: p.read_text(encoding="utf-8") for p in sorted(WORKFLOWS.glob("*.yml"))}


def triggers(text):
    """The events under `on:`, each with the lines nested under it."""
    block = re.search(r"^on:\n((?:(?: .*)?\n)+)", text, re.M)[1]
    found, name = {}, None
    for line in block.splitlines():
        m = re.match(r"^  ([a-z_]+):", line)
        if m:
            name = m[1]
            found[name] = ""
        elif name and line.startswith("    "):
            found[name] += line + "\n"
    return found


def concurrency(text):
    """(group, cancel-in-progress) as written at the top level, or, when
    every job has the same one, on the jobs; else None."""
    m = re.search(r"^concurrency:\n  group: (.+)\n(?:  #.*\n)*(?:  cancel-in-progress: (.+)\n)?", text, re.M)
    if m:
        return (m[1].strip(), (m[2] or "false").strip())
    found = set()
    for body in jobs(text).values():
        j = re.search(r"^    concurrency:\n      group: (.+)\n(?:      cancel-in-progress: (.+)\n)?", body, re.M)
        if not j:
            return None
        found.add((j[1].strip(), (j[2] or "false").strip()))
    return found.pop() if len(found) == 1 else None


def jobs(text):
    """Each job's id with its own lines."""
    body = text[re.search(r"^jobs:\n", text, re.M).end():]
    return {m[1]: m[2] for m in re.finditer(r"^  ([\w-]+):\n((?:(?:    .*|\s*#.*)?\n)*)", body, re.M)}


# ---------- GitHub's expressions, as far as the groups use them ----------

TOKEN = re.compile(r"\s*(?:(\|\||&&|==|!=|!|\(|\)|,)|'((?:[^']|'')*)'|(\d+)|([A-Za-z_][\w.]*))")


class Expression:
    def __init__(self, text, context):
        self.tokens, self.context, at = [], context, 0
        text = text.strip()
        while at < len(text):
            m = TOKEN.match(text, at)
            if not m:
                raise ValueError(f"cannot read {text[at:]!r}")
            op, string, number, word = m.groups()
            self.tokens.append(("op", op) if op else ("str", string.replace("''", "'")) if string is not None
                               else ("num", int(number)) if number else ("word", word))
            at = m.end()
        self.at = 0

    def peek(self):
        return self.tokens[self.at] if self.at < len(self.tokens) else (None, None)

    def take(self, op=None):
        token = self.peek()
        if op is not None and token != ("op", op):
            raise ValueError(f"expected {op}, got {token}")
        self.at += 1
        return token

    def value(self):
        result = self.either()
        if self.at != len(self.tokens):
            raise ValueError(f"left over: {self.tokens[self.at:]}")
        return result

    def either(self):
        left = self.both()
        while self.peek() == ("op", "||"):
            self.take()
            right = self.both()
            left = left if truthy(left) else right
        return left

    def both(self):
        left = self.equal()
        while self.peek() == ("op", "&&"):
            self.take()
            right = self.equal()
            left = right if truthy(left) else left
        return left

    def equal(self):
        left = self.unary()
        if self.peek() in (("op", "=="), ("op", "!=")):
            op = self.take()[1]
            right = self.unary()
            return (left == right) == (op == "==")
        return left

    def unary(self):
        if self.peek() == ("op", "!"):
            self.take()
            return not truthy(self.unary())
        kind, token = self.take()
        if kind == "op" and token == "(":
            inner = self.either()
            self.take(")")
            return inner
        if kind in ("str", "num"):
            return token
        if kind != "word":
            raise ValueError(f"unexpected {token}")
        if self.peek() == ("op", "("):
            self.take()
            args = []
            while self.peek() != ("op", ")"):
                args.append(self.either())
                if self.peek() == ("op", ","):
                    self.take()
            self.take(")")
            if token != "format":
                raise ValueError(f"unknown function {token}")
            return re.sub(r"\{(\d+)\}", lambda m: shown(args[1 + int(m[1])]), args[0])
        if token in ("true", "false", "null"):
            return {"true": True, "false": False, "null": None}[token]
        at = self.context
        for part in token.split("."):
            at = at.get(part) if isinstance(at, dict) else None
        return at


def truthy(value):
    return value not in (None, False, "", 0)


def shown(value):
    return "" if value is None else str(value).lower() if isinstance(value, bool) else str(value)


def fill(template, context):
    """A workflow string with each ${{ }} filled in for one event."""
    return re.sub(r"\$\{\{(.*?)\}\}", lambda m: shown(Expression(m[1], context).value()), template)


def group_of(text, context):
    """(group, cancels a run in progress) of a workflow for one event."""
    group, cancel = concurrency(text)
    return fill(group, context), fill(cancel, context) == "true"


def event(name, ref="refs/heads/main", number=None, action=None, sha="a" * 40, pr_input=None):
    payload = {"action": action}
    if number is not None:
        payload["pull_request"] = {"number": number}
    return {"github": {"event_name": name, "ref": ref, "sha": sha, "event": payload},
            "inputs": {"pr": pr_input} if pr_input else {}}


def pull(number, action="synchronize", ref=None):
    return event("pull_request", ref or f"refs/pull/{number}/merge", number, action)


# ---------- what the sweep cancels ----------

def ago(minutes):
    return (NOW - dt.timedelta(minutes=minutes)).strftime("%Y-%m-%dT%H:%M:%SZ")


def a_run(id, event="pull_request", branch="topic", sha="s1", minutes=60, status="queued", repo=REPO, workflow=1,
          path=".github/workflows/antt.yml"):
    return {"id": id, "event": event, "head_branch": branch, "head_sha": sha, "created_at": ago(minutes),
            "status": status, "workflow_id": workflow, "name": f"w{workflow}", "path": path,
            "head_repository": {"full_name": repo}}


def a_pr(number, sha="s1", ref="topic", repo=REPO, closed=None):
    return {"number": number, "head": {"sha": sha, "ref": ref, "repo": {"full_name": repo}},
            "closed_at": ago(closed) if closed is not None else None}


def planned(runs, open_prs=(), closed_prs=(), started=(), own=None):
    return {i: (why, force) for i, why, force in Q.plan(
        runs, list(open_prs), list(closed_prs), REPO, NOW, lambda r: r["id"] in started, own)}


class Sweep(unittest.TestCase):
    def test_a_closed_pull_requests_runs_are_cancelled(self):
        runs = [a_run(1, minutes=3),                                               # its gate run
                a_run(2, "dynamic", "refs/pull/7/head", minutes=3),                # code scanning's run for it
                a_run(3, minutes=3, status="in_progress"),                         # running counts too
                a_run(4, minutes=3, repo="fork/r"),                                # a fork's pull request
                a_run(5, minutes=3, repo=None)]                                    # the fork is deleted
        runs[4]["head_repository"] = None
        got = planned(runs, closed_prs=[a_pr(7, closed=2)])
        self.assertEqual(sorted(got), [1, 2, 3, 4, 5])
        # Such a run may be force-cancelled: nobody needs its `always()` job.
        self.assertTrue(all(force for _, force in got.values()))

    def test_an_open_pull_requests_head_is_never_cancelled(self):
        runs = [a_run(1, minutes=500), a_run(2, "dynamic", "refs/pull/7/head", minutes=500)]
        self.assertEqual(planned(runs, open_prs=[a_pr(7)]), {})
        # Not even when a closed pull request has the same commit (a land
        # branch and the contributor's branch can share one).
        self.assertEqual(planned(runs, open_prs=[a_pr(7)], closed_prs=[a_pr(8, closed=1)]), {})

    def test_a_commit_no_pull_request_has_waits_out_the_grace_period(self):
        # Superseded, or closed too long ago to be in the list: only age
        # tells, and a pull request opened a moment ago may not be listed yet.
        young, old = a_run(1, sha="gone", minutes=9), a_run(2, sha="gone", minutes=11)
        self.assertEqual(sorted(planned([young, old], open_prs=[a_pr(7)])), [2])

    def test_a_run_made_after_the_close_is_not_taken_for_the_closed_one(self):
        # PR 8 closed five minutes ago; a run made two minutes ago with the
        # same commit belongs to a pull request opened since.
        self.assertEqual(planned([a_run(1, minutes=2)], closed_prs=[a_pr(8, closed=5)]), {})

    def test_on_main_an_older_run_that_has_not_started_is_cancelled(self):
        runs = [a_run(1, "push", "main", minutes=30), a_run(2, "push", "main", minutes=20),
                a_run(3, "push", "main", minutes=10)]
        got = planned(runs)
        self.assertEqual(sorted(got), [1, 2])
        self.assertFalse(any(force for _, force in got.values()))
        # Code scanning's runs on main are swept the same way.
        self.assertEqual(sorted(planned([a_run(1, "dynamic", "main", minutes=30),
                                         a_run(2, "dynamic", "main", minutes=5)])), [1])

    def test_a_started_run_on_main_is_never_cancelled(self):
        runs = [a_run(1, "push", "main", minutes=30, status="in_progress"),
                a_run(2, "push", "main", minutes=20),   # reads `queued`, yet a job of it has run
                a_run(3, "push", "main", minutes=10)]
        self.assertEqual(planned(runs, started={2}), {})

    def test_queued_does_not_mean_not_started(self):
        # A run is `queued` again whenever its next job waits for a runner.
        self.assertFalse(Q.started([]))
        self.assertFalse(Q.started([{"status": "queued", "conclusion": None}]))
        self.assertFalse(Q.started([{"status": "completed", "conclusion": "skipped"}]))
        self.assertTrue(Q.started([{"status": "completed", "conclusion": "success"},
                                   {"status": "queued", "conclusion": None}]))
        self.assertTrue(Q.started([{"status": "in_progress", "conclusion": None}]))

    def test_each_workflow_on_main_keeps_its_newest_run(self):
        runs = [a_run(1, "push", "main", minutes=30, workflow=1), a_run(2, "push", "main", minutes=20, workflow=2)]
        self.assertEqual(planned(runs), {})

    def test_other_runs_on_main_are_left_alone(self):
        runs = [a_run(i, kind, "main", minutes=500 - i) for i, kind in enumerate(
            ["schedule", "workflow_run", "workflow_dispatch", "issues", "issue_comment"], 1)]
        runs += [a_run(9, "schedule", "main", minutes=1), a_run(10, "workflow_dispatch", "main", minutes=1)]
        self.assertEqual(planned(runs), {})

    def test_a_branch_without_an_open_pull_request_runs_nothing(self):
        runs = [a_run(1, "workflow_dispatch", "land-7", minutes=31), a_run(2, "push", "land-7", minutes=31),
                a_run(3, "workflow_dispatch", "land-7", minutes=29),      # the PR may be opened next
                a_run(4, "workflow_dispatch", "upstream-sync", minutes=90),
                a_run(5, "workflow_dispatch", "land-7", minutes=90, repo="fork/r"),
                a_run(6, "workflow_dispatch", "land-7", minutes=31, path=".github/workflows/trusted-base.yml@refs/heads/land-7")]
        got = planned(runs, open_prs=[a_pr(3, ref="upstream-sync"), a_pr(4, ref="land-7", repo="fork/r")])
        self.assertEqual(sorted(got), [1, 2, 6])

    def test_a_run_started_by_hand_on_a_branch_is_never_cancelled(self):
        # They take longer than the grace period: the check of a branch hours, the compiler's build most of a day.
        gates = {Path(gate).name for gate in Q.BRANCH_GATES}
        by_hand = {name: text for name, text in workflow_texts().items()
                   if "workflow_dispatch" in triggers(text) and name not in gates}
        self.assertLessEqual({"check-branch.yml", "bootstrap.yml", "crypto-proofs.yml"}, set(by_hand))
        paths = [f".github/workflows/{name}{ref}" for name in by_hand for ref in ("", "@refs/heads/topic")]
        self.assertEqual(planned([a_run(i, "workflow_dispatch", "topic", minutes=200, status="in_progress", path=path)
                                  for i, path in enumerate(paths, 1)]), {})
        # Since the sweep leaves them alone, each of their jobs has to end by itself.
        for name, text in by_hand.items():
            for job, body in jobs(text).items():
                if not re.search(r"(?m)^    uses: ", body):
                    self.assertRegex(body, r"(?m)^    timeout-minutes: \d+$", f"{name}: {job}")

    def test_the_gates_that_the_sweep_knows_are_those_our_workflows_start_on_a_branch(self):
        texts = [*workflow_texts().values(), (HERE / "automerge_bot.py").read_text(encoding="utf-8")]
        started = {name for text in texts for name, ref in re.findall(
            r'gh"?,? "?workflow"?,? "?run"?,? "?([\w-]+\.yml)"?,? "?--ref"?,? "?([\w.$-]+)', re.sub(r"(?m)^ *#.*$", "", text))
            if ref != "main"}
        self.assertEqual(started, {Path(gate).name for gate in Q.BRANCH_GATES})

    def test_the_sweep_never_cancels_itself_or_a_finished_run(self):
        runs = [a_run(1, sha="gone"), a_run(2, sha="gone", status="completed")]
        self.assertEqual(planned(runs, own=1), {})

    def fake(self, runs, still=(), open_prs=(), closed_prs=(), caches=()):
        """An API with `runs` active; after the cancels only `still` are."""
        calls, state = [], {"runs": runs}
        quiet = mock.patch.object(Q, "log", lambda msg: None)   # not into the job's summary
        quiet.start()
        self.addCleanup(quiet.stop)

        def pages(path):
            if "/pulls?" in path:
                return list(open_prs)
            if "/caches?" in path:
                return list(caches)
            status = re.search(r"status=(\w+)", path)[1]
            return [r for r in state["runs"] if r["status"] == status]

        def api(path, *args, check=True):
            if "-X" in args:
                calls.append(path.rsplit("/", 2)[-2:] if "/runs/" in path else ["cache", path.rsplit("/", 1)[-1]])
                return {}
            if path.endswith("/jobs?per_page=100"):
                return {"jobs": []}
            return list(closed_prs)

        def sleep(seconds):
            state["runs"] = [r for r in runs if r["id"] in still]
        return calls, dict(api=api, pages=pages, sleep=sleep, now=NOW)

    def test_a_cancelled_run_that_still_waits_is_force_cancelled(self):
        # Run 1 keeps waiting for its `always()` job; run 2 went away.
        runs = [a_run(1, sha="gone"), a_run(2, sha="gone")]
        calls, fake = self.fake(runs, still={1})
        Q.sweep(REPO, False, **fake)
        self.assertEqual(calls, [["1", "cancel"], ["2", "cancel"], ["1", "force-cancel"]])

    def test_a_run_on_main_is_never_force_cancelled(self):
        runs = [a_run(1, "push", "main", minutes=30), a_run(2, "push", "main", minutes=5)]
        calls, fake = self.fake(runs, still={1, 2})
        Q.sweep(REPO, False, **fake)
        self.assertEqual(calls, [["1", "cancel"]])

    def test_a_dry_run_cancels_nothing(self):
        calls, fake = self.fake([a_run(1, sha="gone")], still={1})
        Q.sweep(REPO, True, **fake)
        self.assertEqual(calls, [])

    def test_one_sweep_spends_a_bounded_share_of_the_api_budget(self):
        runs = [a_run(i, sha="gone") for i in range(1, Q.MAX_CANCELS + 50)]
        caches = [{"id": i, "ref": f"refs/pull/{i}/merge"} for i in range(1, Q.MAX_CACHE_DELETES + 30)]
        calls, fake = self.fake(runs, caches=caches)
        Q.sweep(REPO, False, **fake)
        self.assertEqual(len(calls), Q.MAX_CANCELS + Q.MAX_CACHE_DELETES)
        # Six sweeps an hour, each cancel, job read and cache delete one call, the token has 1000.
        self.assertLessEqual(6 * (2 * Q.MAX_CANCELS + Q.MAX_JOB_READS + Q.MAX_CACHE_DELETES), 1500)

    def test_default_setup_code_scanning_runs_are_force_cancelled(self):
        scan = dict(a_run(1, "dynamic", "refs/pull/7/head", minutes=30), path="dynamic/github-code-scanning/codeql")
        main = dict(a_run(2, "dynamic", "main", minutes=5), path="dynamic/github-code-scanning/codeql")
        ghost = dict(a_run(3, "dynamic", "main", minutes=60 * 25), path="dynamic/github-code-scanning/codeql")
        own = a_run(4, "push", "main", minutes=5)   # codeql.yml's own run on main stays
        got = planned([scan, main, ghost, own], open_prs=[a_pr(7)])
        # Even the open pull request's head: default setup is off, codeql.yml scans.
        self.assertEqual(sorted(got), [1, 2])
        self.assertTrue(all(force == "now" for _, force in got.values()))
        calls, fake = self.fake([scan, main], open_prs=[a_pr(7)])
        Q.sweep(REPO, False, **fake)
        self.assertEqual(calls, [["1", "force-cancel"], ["2", "force-cancel"]])

    def test_default_setup_turned_on_again_fails_the_sweep_and_old_runs_are_said(self):
        new = dict(a_run(1, "dynamic", "main", minutes=5), path="dynamic/github-code-scanning/codeql")
        old = dict(a_run(3, "dynamic", "main", minutes=60 * 25), path="dynamic/github-code-scanning/codeql")
        for dry_run in (True, False):
            self.assertEqual(Q.sweep(REPO, dry_run, **self.fake([new])[1]), 1)
        said = []
        fake = self.fake([old])[1]
        with mock.patch.object(Q, "log", said.append):
            self.assertEqual(Q.sweep(REPO, False, **fake), 0)
        self.assertIn("1 old run(s)", "\n".join(said))

    def test_a_run_of_any_workflow_left_queued_for_a_day_fails_the_sweep(self):
        lost = dict(a_run(5, "schedule", "main", minutes=-60 * 24), status="queued")
        waiting = dict(a_run(6, "schedule", "main", minutes=-60 * 80), status="queued")
        said = []
        fake = self.fake([lost, waiting])[1]
        with mock.patch.object(Q, "log", said.append):
            self.assertEqual(Q.sweep(REPO, True, **{**fake, "now": NOW + dt.timedelta(days=4)}), 1)
        self.assertIn("1 run(s) queued for over", "\n".join(said))

    def test_caches_of_closed_pull_requests_are_deleted(self):
        caches = [{"id": 1, "ref": "refs/pull/7/merge"}, {"id": 2, "ref": "refs/pull/8/merge"},
                  {"id": 3, "ref": "refs/heads/main"}, {"id": 4, "ref": "refs/pull/9/head"}]
        self.assertEqual([c["id"] for c in Q.stale_caches(caches, [a_pr(7)])], [2, 4])
        calls, fake = self.fake([], open_prs=[a_pr(7)], caches=caches)
        Q.sweep(REPO, False, **fake)
        self.assertEqual(calls, [["cache", "2"], ["cache", "4"]])
        calls, fake = self.fake([], open_prs=[a_pr(7)], caches=caches)
        Q.sweep(REPO, True, **fake)
        self.assertEqual(calls, [])

    def test_past_the_job_read_limit_a_run_counts_as_started(self):
        runs = [a_run(i, "push", "main", minutes=1000 - i) for i in range(1, Q.MAX_JOB_READS + 20)]
        calls, fake = self.fake(runs)
        Q.sweep(REPO, False, **fake)
        self.assertEqual(len(calls), Q.MAX_JOB_READS)


# ---------- what a push to main is judged by ----------

def main_run(id, conclusion="failure", event="push", sha=None, branch="main", repo=REPO):
    return {"id": id, "conclusion": conclusion, "event": event, "head_branch": branch,
            "head_sha": sha or f"sha{id}", "head_repository": {"full_name": repo}}


class GcYaml(unittest.TestCase):
    """GC.yaml is the collector's policy: each rule has a test, each limit is read."""
    TEXT = Q.GC_YAML.read_text(encoding="utf-8")

    def rules(self, text):
        block = re.search(r"^rules:\n((?:(?:  .*)?\n)+)", text, re.M)[1]
        return dict(re.findall(r"^  - id: ([a-z-]+)\n(?:    .*\n)*?    test: (\w+)", block, re.M))

    def test_every_rule_names_a_test_that_exists(self):
        rules = self.rules(self.TEXT)
        self.assertGreaterEqual(len(rules), 6)
        tests = set(re.findall(r"def (test_\w+)", Path(__file__).read_text(encoding="utf-8")))
        for rule, test in rules.items():
            self.assertIn(test, tests, rule)

    def test_every_limit_is_read_by_the_collector(self):
        source = Path(Q.__file__).read_text(encoding="utf-8")
        for name in Q.gc_limits(self.TEXT):
            self.assertIn(f'LIMITS["{name}"]', source, name)

    def test_every_kind_the_collector_removes_has_a_rule(self):
        # A collector rule this file lacks is policy no one reviewed.
        source = Path(Q.__file__).read_text(encoding="utf-8")
        kinds = set(re.findall(r'what == "(\w+)"', source))
        self.assertEqual(kinds, {"scan", "pull", "branch", "main"})
        self.assertIn("stale_caches", source)
        self.assertIn("closed-pr-caches", self.TEXT)

    def test_a_rule_without_a_test_is_caught(self):
        bad = self.TEXT.replace("test: test_caches_of_closed_pull_requests_are_deleted", "test: test_nothing_here")
        tests = set(re.findall(r"def (test_\w+)", Path(__file__).read_text(encoding="utf-8")))
        self.assertNotIn(self.rules(bad)["closed-pr-caches"], tests)


class TheFileAlone(unittest.TestCase):
    def test_a_sweep_needs_no_other_file(self):
        # tools/gc/gc.py runs it from a folder that holds only this file and GC.yaml.
        with tempfile.TemporaryDirectory() as tmp:
            scripts = Path(tmp, ".github", "scripts")
            scripts.mkdir(parents=True)
            (scripts / "ci_queue.py").write_bytes(Path(Q.__file__).read_bytes())
            Path(tmp, "GC.yaml").write_text(Q.GC_YAML.read_text(encoding="utf-8"), encoding="utf-8")
            done = subprocess.run([sys.executable, "-I", "-B", str(scripts / "ci_queue.py"), "sweep"], text=True,
                                  capture_output=True, env={k: v for k, v in os.environ.items() if k != "GH_REPO"})
        self.assertEqual((done.returncode, done.stderr.strip()), (1, "GH_REPO is not set"))


class Fetches(unittest.TestCase):
    def test_the_required_checks_try_a_download_again(self):
        # One failed download must not turn every open pull request red.
        text = (WORKFLOWS / "antt.yml").read_text(encoding="utf-8")
        curls = re.findall(r"^ *curl .*$", text, re.M)
        self.assertTrue(curls)
        for line in curls:
            self.assertIn("--retry", line)
        for before in re.findall(r"((?:.*\n){1})[^\n#]*git fetch[^\n]*https://", text):
            self.assertRegex(before, r"^ *for wait in ")


class PassedBase(unittest.TestCase):
    # The landing gate is advisory and red on main, so a run whose ci-ok
    # passed still ends `failure`: the job decides, not the run.
    JOBS = {1: [{"name": "ci-ok", "conclusion": "success"}, {"name": "landing", "conclusion": "failure"}],
            2: [{"name": "ci-ok", "conclusion": "failure"}]}

    def base(self, runs):
        return Q.passed_base(runs, REPO, lambda i: self.JOBS.get(i, []))

    def test_the_newest_finished_run_decides(self):
        self.assertEqual(self.base([main_run(1), main_run(2)]), "sha1")
        # After a red run every job runs again: an older green one is not used.
        self.assertIsNone(self.base([main_run(2), main_run(1)]))
        self.assertIsNone(self.base([]))

    def test_cancelled_runs_tested_nothing(self):
        self.assertEqual(self.base([main_run(9, "cancelled"), main_run(1)]), "sha1")
        self.assertIsNone(self.base([main_run(1, "cancelled")]))

    def test_passed_base_and_the_merge_bot_agree(self):
        # One answer to "did main pass?": a run whose job got no machine says nothing to either.
        jobs = {**self.JOBS, 3: [{"name": "ci-ok", "conclusion": "failure"},
                                 {"name": "macos", "conclusion": "cancelled", "runner_name": "", "steps": []}]}
        for ids in ([3, 1], [3, 2], [1, 2], [2, 1], [3], []):
            runs = [main_run(i) for i in ids]
            base = Q.passed_base(runs, REPO, lambda i: jobs[i])
            self.assertEqual(base is None, G.main_red(runs, REPO, lambda i: jobs[i]), ids)
        self.assertEqual(Q.passed_base([main_run(3), main_run(1)], REPO, lambda i: jobs[i]), "sha1")

    def test_only_runs_of_main_in_this_repo_count(self):
        for other in (main_run(1, branch="topic"), main_run(1, repo="fork/r"), main_run(1, event="pull_request")):
            self.assertIsNone(self.base([other, main_run(2)]), other)
        self.assertEqual(self.base([main_run(1, event="workflow_dispatch")]), "sha1")


def step_script(workflow, step_id):
    """The `run:` text of one step, as the runner would get it."""
    text = (WORKFLOWS / workflow).read_text(encoding="utf-8")
    block = re.search(rf"^      - id: {step_id}\n(?:        .*\n)*?        run: \|\n((?:(?:          .*)?\n)+)", text, re.M)[1]
    return "".join(line[10:] if line.strip() else "\n" for line in block.splitlines(keepends=True))


STUB = "import os, sys\nb = os.environ.get('STUB_BASE')\n" \
       "if sys.argv[1:] != ['passed-base', 'antt.yml'] or not b: sys.exit(1)\nprint(b)\n"


STACK_TEST_SH = 'CRATES=(\n  "a:rattle_a:"\n  "b:rattle_b:rattle_a"\n  "c:rattle_c:"\n)\n'
STACK_CONTROLS = 'CONTROLS = [("a", "a/x.rs"), ("b", "b/x.rs"), ("b", "a/x.rs"), ("c", "c/x.rs")] + [("c", "c/y.rs")] * 900\n'


class WhatAPushToMainStarts(unittest.TestCase):
    """Runs the `changes` job's own script from antt.yml in a small repository."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.addCleanup(self.tmp.cleanup)
        self.git("init", "-q", "-b", "main")
        (self.dir / "run.sh").write_text(step_script("antt.yml", "diff"))
        self.first = self.commit({"antt/a.rs": "1", "stack/s.rs": "1", "docs/d.md": "1",
                                  ".github/scripts/ci_queue.py": STUB, ".gitignore": "run.sh\nout\n",
                                  ".github/scripts/stack_scope.py": (HERE / "stack_scope.py").read_text(),
                                  "stack/test.sh": STACK_TEST_SH, "stack/controls.py": STACK_CONTROLS})

    def git(self, *args):
        env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t",
                   GIT_COMMITTER_EMAIL="t@t", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)
        return subprocess.run(["git", *args], cwd=self.dir, env=env, check=True,
                              capture_output=True, text=True).stdout.strip()

    def commit(self, files):
        for path, data in files.items():
            (self.dir / path).parent.mkdir(parents=True, exist_ok=True)
            (self.dir / path).write_text(data)
        self.git("add", "-A")
        self.git("commit", "-qm", "c")
        return self.git("rev-parse", "HEAD")

    def outputs(self, event="push", ref="main", passed=None, base="", head="", whole=""):
        out = self.dir / "out"
        out.write_text("")
        env = {k: v for k, v in os.environ.items() if k != "STUB_BASE"}
        env.update(EVENT=event, REF=ref, BASE=base, HEAD=head, WHOLE=whole, GITHUB_OUTPUT=str(out))
        if passed:
            env["STUB_BASE"] = passed
        subprocess.run(["bash", "-e", "run.sh"], cwd=self.dir, env=env, check=True, capture_output=True)
        self.all = dict(line.split("=", 1) for line in out.read_text().splitlines())
        return {k: v for k, v in self.all.items() if k in ("antt", "stack")}

    def scope(self):
        return self.all["stack_crates"], self.all["stack_controls"], self.all["stack_parts"]

    def test_a_pull_request_runs_only_the_controls_its_crates_can_break(self):
        self.git("checkout", "-q", "-b", "topic")
        a = self.commit({"stack/a/x.rs": "2"})
        self.outputs("pull_request", "7/merge", base=self.first, head=a)
        self.assertEqual(self.scope(), ("a b", "true", "[1]"))
        docs = self.commit({"docs/d.md": "3"})
        self.outputs("pull_request", "7/merge", base=a, head=docs)
        self.assertEqual(self.scope(), ("", "false", "[1]"))
        shared = self.commit({"stack/test.sh": STACK_TEST_SH + "\n"})
        self.outputs("pull_request", "7/merge", base=docs, head=shared)
        self.assertEqual(self.scope(), ("", "true", "[1,2,3,4]"))
        # A change that brings its own control runs that crate's controls, not all of them.
        control = self.commit({"stack/controls.py": STACK_CONTROLS.replace('("c", "c/x.rs")', '("a", "a/y.rs"), ("c", "c/x.rs")')})
        self.outputs("pull_request", "7/merge", base=shared, head=control)
        self.assertEqual(self.scope(), ("a", "true", "[1]"))
        runner = self.commit({"stack/controls.py": STACK_CONTROLS + "PER_RUN = 1\n"})
        self.outputs("pull_request", "7/merge", base=control, head=runner)
        self.assertEqual(self.scope(), ("", "true", "[1,2,3,4]"))

    def test_a_pull_request_opens_a_browser_only_for_the_crates_it_reaches(self):
        page = "from chrome import Chrome\n"
        base = self.commit({"stack/b/test.py": page, "stack/c/test.py": page})
        self.git("checkout", "-q", "-b", "topic")
        for files, wanted in (({"stack/a/x.rs": "2"}, "b/test.py"), ({"docs/d.md": "3"}, ""),
                              ({"stack/test.sh": STACK_TEST_SH + "\n"}, "b/test.py c/test.py"),
                              ({".github/scripts/stack_browser.py": "2"}, "b/test.py c/test.py")):
            head = self.commit(files)
            stack = self.outputs("pull_request", "7/merge", base=base, head=head)["stack"]
            self.assertEqual((self.all["stack_browser"], stack), (wanted, "true" if wanted else "false"), files)
            base = head

    def move(self, old, new, **files):
        (self.dir / old).unlink()
        return self.commit({new: "// the same text\n", **files})

    def test_a_file_moved_out_of_a_crate_still_counts_there(self):
        base = self.commit({"stack/a/x.rs": "// the same text\n"})
        self.git("checkout", "-q", "-b", "topic")
        head = self.move("stack/a/x.rs", "stack/cargo-rattle/x.rs")
        self.outputs("pull_request", "7/merge", base=base, head=head)
        self.assertEqual(self.scope(), ("a b", "true", "[1]"))
        self.git("checkout", "-q", "-b", "other", base)
        # a's own control goes with the file; b's still plants its bug in a/x.rs.
        controls = STACK_CONTROLS.replace('("a", "a/x.rs"), ', "")
        head = self.move("stack/a/x.rs", "stack/c/x.rs", **{"stack/controls.py": controls})
        self.outputs("pull_request", "7/merge", base=base, head=head)
        self.assertEqual(self.scope(), ("b c", "true", "[1,2,3,4]"))

    def test_a_file_moved_out_of_antt_on_main_still_counts_there(self):
        base = self.commit({"antt/a.rs": "// the same text\n"})
        self.move("antt/a.rs", "docs/a.rs")
        self.assertEqual(self.outputs(passed=base), {"antt": "true", "stack": "false"})

    def test_a_push_to_main_runs_only_its_scope(self):
        # Every control on every push took three machine-hours a merge, to test again what the pull request had tested.
        self.commit({"stack/a/x.rs": "2"})
        self.assertEqual(self.outputs(passed=self.first), {"antt": "false", "stack": "true"})
        self.assertEqual(self.scope(), ("a b", "true", "[1]"))
        # What main changed since its last green run counts, not the newest push alone.
        self.commit({"stack/c/y.rs": "2"})
        self.outputs(passed=self.first)
        self.assertEqual(self.scope(), ("a b c", "true", "[1,2,3,4]"))
        self.outputs("workflow_dispatch", passed=self.first)
        self.assertEqual(self.scope(), ("a b c", "true", "[1,2,3,4]"))
        self.outputs()  # no commit passed: everything()
        self.assertEqual(self.scope(), ("", "true", "[1,2,3,4]"))

    def test_a_run_asked_to_be_whole_runs_everything(self):
        self.commit({"docs/d.md": "2"})
        for event, ref in (("workflow_dispatch", "main"), ("workflow_dispatch", "topic")):
            self.assertEqual(self.outputs(event, ref, passed=self.first, whole="true"), {"antt": "true", "stack": "true"})
            self.assertEqual(self.scope(), ("", "true", "[1,2,3,4]"))
        # GitHub writes `false` for the input that was not set.
        self.assertEqual(self.outputs("workflow_dispatch", passed=self.first, whole="false"), {"antt": "false", "stack": "false"})

    def test_a_push_of_only_pages_and_docs_starts_no_heavy_job(self):
        self.commit({"docs/d.md": "2", "site/index.html": "2", "rfcs/r.md": "2", "README.md": "2"})
        self.assertEqual(self.outputs(passed=self.first), {"antt": "false", "stack": "false"})
        self.assertEqual(self.outputs("workflow_dispatch", passed=self.first), {"antt": "false", "stack": "false"})

    def test_a_push_that_touches_code_starts_its_jobs(self):
        self.commit({"antt/a.rs": "2"})
        self.assertEqual(self.outputs(passed=self.first), {"antt": "true", "stack": "false"})
        self.commit({"stack/s.rs": "2"})
        self.assertEqual(self.outputs(passed=self.first), {"antt": "true", "stack": "true"})

    def test_a_change_whose_own_run_was_replaced_is_still_tested(self):
        # The push that changed antt/ never ran: a docs push took its place
        # in the queue. Judged by its own parent, that docs push would start
        # nothing, and the antt change would never be tested on main.
        self.commit({"antt/a.rs": "2"})
        self.commit({"docs/d.md": "2"})
        self.assertEqual(self.outputs(passed=self.first), {"antt": "true", "stack": "false"})

    def test_with_no_commit_that_passed_everything_runs(self):
        self.commit({"docs/d.md": "2"})
        self.assertEqual(self.outputs(), {"antt": "true", "stack": "true"})
        self.assertEqual(self.outputs(passed="0" * 40), {"antt": "true", "stack": "true"})
        self.git("checkout", "-q", "--orphan", "other")
        aside = self.commit({"docs/x.md": "1"})
        self.git("checkout", "-q", "main")
        self.assertEqual(self.outputs(passed=aside), {"antt": "true", "stack": "true"})

    def test_a_pull_request_is_judged_by_its_merge(self):
        self.git("checkout", "-q", "-b", "topic")
        docs = self.commit({"docs/d.md": "2"})
        code = self.commit({"stack/s.rs": "2"})
        # A pull request never asks which commit passed: STUB_BASE is unset.
        self.assertEqual(self.outputs("pull_request", "7/merge", base=self.first, head=docs),
                         {"antt": "false", "stack": "false"})
        self.assertEqual(self.outputs("pull_request", "7/merge", base=self.first, head=code),
                         {"antt": "false", "stack": "true"})
        # A pull request whose branch is named main is still a pull request.
        self.assertEqual(self.outputs("pull_request", "main", base=self.first, head=docs),
                         {"antt": "false", "stack": "false"})


# ---------- what the workflow files must keep ----------

class Workflows(unittest.TestCase):
    def setUp(self):
        self.texts = workflow_texts()
        self.on = {name: triggers(text) for name, text in self.texts.items()}

    def test_the_expression_reader_reads_what_the_groups_use(self):
        ctx = pull(7)
        self.assertEqual(fill("a-${{ github.ref }}", ctx), "a-refs/pull/7/merge")
        self.assertEqual(fill("${{ github.event_name == 'push' && format('-{0}', github.sha) || '' }}", ctx), "")
        self.assertEqual(fill("${{ github.event.pull_request.number || inputs.pr }}", event("workflow_dispatch", pr_input="9")), "9")
        self.assertEqual(fill("${{ github.event_name == 'pull_request' }}", ctx), "true")
        self.assertEqual(fill("${{ !(github.event_name != 'pull_request') && format('pr-{0}', github.event.pull_request.number) }}", ctx), "pr-7")
        with self.assertRaises(ValueError):
            fill("${{ github.ref ? 1 }}", ctx)

    def test_main_pushes_share_one_group_and_are_never_cancelled(self):
        pushed = [name for name, on in self.on.items() if "push" in on]
        self.assertIn("antt.yml", pushed)
        for name in pushed:
            first = group_of(self.texts[name], event("push", sha="a" * 40))
            second = group_of(self.texts[name], event("push", sha="b" * 40))
            # One group: one run goes on, the newest push waits, and a push
            # that was still waiting is replaced. Never cancel-in-progress:
            # the merge bot needs a finished run of main.
            self.assertEqual(first[0], second[0], name)
            self.assertFalse(first[1], name)

    def test_only_main_starts_runs_on_a_push(self):
        for name, on in self.on.items():
            if "push" in on:
                self.assertRegex(on["push"], r"(?m)^    branches: \[main\]$", name)
                self.assertNotIn("tags", on["push"], name)

    def test_a_pull_request_keeps_one_run_per_workflow(self):
        seen = {}
        for name, on in self.on.items():
            if "pull_request" not in on or name == "pr-closed.yml":
                continue
            text = self.texts[name]
            mine, cancels = group_of(text, pull(7))
            self.assertTrue(cancels, f"{name}: a newer push to a pull request must cancel its older run")
            self.assertNotEqual(mine, group_of(text, pull(8))[0], name)
            # No two workflows share a group (they would cancel each other),
            # and a pull request never lands in a group main uses.
            self.assertNotIn(mine, seen, name)
            seen[mine] = name
            for main in (event("push"), event("workflow_dispatch"), event("schedule")):
                self.assertNotEqual(mine, group_of(text, main)[0], name)
            if "closed" in on["pull_request"]:
                # On a merged pull request's closed event the ref is the base branch.
                self.assertEqual(mine, group_of(text, pull(7, "closed", "refs/heads/main"))[0], name)
        self.assertGreaterEqual(len(seen), 4)

    def test_every_workflow_that_can_pile_up_has_a_group(self):
        for name, on in self.on.items():
            if set(on) & {"push", "pull_request", "schedule", "workflow_run"}:
                self.assertIsNotNone(concurrency(self.texts[name]), f"{name} has no concurrency group")

    def test_the_required_checks_always_report(self):
        # Never a path filter on the workflow of a required check: the check
        # would not report on a pull request the filter leaves out, and the
        # pull request could never merge. The jobs skip themselves instead.
        self.assertEqual(self.on["antt.yml"]["pull_request"], "")
        self.assertNotIn("paths", self.on["trusted-base.yml"]["pull_request"])
        ci_ok = jobs(self.texts["antt.yml"])["ci-ok"]
        # always(): a cancelled run reports ci-ok as failed, never as skipped
        # (a skipped required check reads as passed).
        self.assertIn("    if: always()\n", ci_ok)
        needs = re.search(r"^    needs: \[(.+)\]$", ci_ok, re.M)[1].split(", ")
        self.assertLessEqual({"changes", "antt", "stack", "repo"}, set(needs))

    def test_no_merge_waits_for_a_mac(self):
        for name in ("antt.yml", "trusted-base.yml"):
            for job, text in jobs(self.texts[name]).items():
                self.assertNotRegex(text, r"(?i)runs-on:.*macos", f"{name}: {job}")
        # The Mac build still runs, by the clock and for a release that calls it.
        self.assertLessEqual({"schedule", "workflow_call"}, set(self.on["macos-build.yml"]))
        mac = jobs(self.texts["macos-build.yml"])["macos"]
        self.assertIn("    runs-on: macos-latest\n", mac)
        linux = jobs(self.texts["antt.yml"])["antt"]
        steps = re.compile(r"(?m)^        run: (.+)$")
        self.assertEqual(steps.findall(mac), steps.findall(linux))
        self.assertGreaterEqual(len(steps.findall(mac)), 4)

    def test_the_repo_checks_job_runs_these_tests(self):
        repo = jobs(self.texts["antt.yml"])["repo"]
        self.assertIn("python3 -B -m unittest discover -s .github/scripts -p 'test_*.py'", repo)
        # It runs on everything but a pull request that `changes` sent back, where ci-ok is red already.
        self.assertEqual(re.findall(r"(?m)^    if: (.+)$", repo), [
            "${{ !cancelled() && (github.event_name != 'pull_request' || needs.changes.result == 'success') }}"])

    def test_a_run_on_main_asks_which_commit_passed(self):
        changes = jobs(self.texts["antt.yml"])["changes"]
        self.assertIn("ci_queue.py passed-base antt.yml", changes)
        self.assertIn("      actions: read", changes)


if __name__ == "__main__":
    unittest.main()
