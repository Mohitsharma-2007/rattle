#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Tests for nightly.py: a red scheduled job has one issue, and a long daily
job doesn't repeat a run that passed.

Run: python3 -m unittest discover -s .github/scripts -p 'test_nightly.py'
"""
import contextlib
import io
import re
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_slots as S  # noqa: E402
import nightly as N  # noqa: E402

NAME = "windows-tests.yml"
TEXTS = {p.name: p.read_text(encoding="utf-8") for p in S.WORKFLOWS.glob("*.yml")}


def run(id, conclusion, sha="a" * 40):
    return {"id": id, "conclusion": conclusion, "head_sha": sha, "html_url": f"https://example.test/runs/{id}",
            "created_at": f"2026-12-{id:02}T02:43:00Z"}


def job(name, minutes, conclusion="cancelled"):
    return {"name": name, "conclusion": conclusion, "runner_name": "r", "steps": [{}],
            "started_at": "2026-12-20T00:00:00Z", "completed_at": f"2026-12-20T{minutes // 60:02}:{minutes % 60:02}:00Z"}


class GitHub:
    """Its answers, and the issues it keeps."""

    def __init__(self):
        self.runs, self.jobs, self.issues, self.writes = [], [], [], []

    def __call__(self, path, *args, check=True):
        if "/actions/workflows/" in path:
            if self.runs is None:
                return None
            passed = "status=success" in path  # else every one that ended
            return {"workflow_runs": [r for r in self.runs if not passed or r["conclusion"] == "success"]}
        if path.endswith("/jobs?per_page=100"):
            return {"jobs": self.jobs}
        if "/issues?" in path:
            return [i for i in self.issues if i["open"]]
        fields = dict(a.split("=", 1) for a in args if "=" in a)
        self.writes.append((path, fields))
        if path.endswith("/issues"):
            self.issues.append({"number": len(self.issues) + 1, "open": True, **fields})
        elif not path.endswith("/comments"):
            issue = self.issues[int(path.rsplit("/", 1)[1]) - 1]
            issue.update(fields, open=fields.get("state") != "closed")
        return {}


class Watch(unittest.TestCase):
    def setUp(self):
        self.hub = GitHub()

    def after(self, *runs, dry=False):
        """What is written when these are the scheduled runs, newest first."""
        self.hub.runs, self.hub.writes = (None if runs == (None,) else list(runs)), []
        with contextlib.redirect_stdout(io.StringIO()):
            N.watch("o/r", NAME, dry, self.hub)
        return self.hub.writes

    def test_red_days_have_one_issue_and_no_comment(self):
        self.after(run(1, "failure"))
        self.after(run(2, "failure"), run(1, "failure"))
        self.assertEqual(len(self.hub.issues), 1)
        self.assertIn("Failed runs since the last one that passed: 2", self.hub.issues[0]["body"])
        self.assertIn("https://example.test/runs/2", self.hub.issues[0]["body"])
        self.assertEqual([p for p, _ in self.hub.writes], ["repos/o/r/issues/1"])

    def test_green_closes_it_with_one_comment_and_then_nothing(self):
        self.after(run(1, "failure"))
        writes = self.after(run(2, "success"), run(1, "failure"))
        self.assertEqual([p for p, _ in writes], ["repos/o/r/issues/1/comments", "repos/o/r/issues/1"])
        self.assertFalse(self.hub.issues[0]["open"])
        self.assertEqual(self.after(run(3, "success"), run(2, "success")), [])

    def test_a_cancelled_run_opens_nothing_and_closes_nothing(self):
        self.hub.jobs = [job("cargo test (Windows x86-64)", 10)]
        self.assertEqual(self.after(run(1, "cancelled")), [])
        self.after(run(1, "failure"))
        self.assertEqual(self.after(run(2, "cancelled")), [])
        self.after(run(2, "cancelled"), run(1, "failure"))
        self.assertTrue(self.hub.issues[0]["open"])
        self.assertIn("since the last one that passed: 1", self.hub.issues[0]["body"])

    def test_a_run_its_time_limit_ended_is_red(self):
        self.hub.jobs = [job("cargo test (Windows x86-64)", 240)]
        self.after(run(1, "cancelled"))
        self.assertEqual(len(self.hub.issues), 1)

    def test_no_answer_from_github_leaves_the_issue_as_it_is(self):
        self.after(run(1, "failure"))
        self.assertEqual(self.after(None), [])

    def test_a_dry_run_writes_nothing(self):
        self.assertEqual(self.after(run(1, "failure"), dry=True), [])


class Needed(unittest.TestCase):
    def needed(self, *runs):
        hub = GitHub()
        hub.runs = None if runs == (None,) else list(runs)
        return N.needed("o/r", NAME, "a" * 40, hub)

    def test_a_commit_that_passed_is_not_run_again(self):
        self.assertFalse(self.needed(run(1, "success")))

    def test_a_new_commit_a_red_one_and_an_unknown_one_run(self):
        self.assertTrue(self.needed(run(1, "success", sha="b" * 40)))
        self.assertTrue(self.needed(run(1, "failure")))
        self.assertTrue(self.needed())
        self.assertTrue(self.needed(None))


class Workflows(unittest.TestCase):
    def test_every_workflow_that_runs_by_the_clock_is_watched(self):
        listed = re.search(r"^    workflows: \[(.*)\]$", TEXTS["nightly.yml"], re.M)[1].split(", ")
        named = {re.search(r"^name: (.*)$", TEXTS[name], re.M)[1] for name in N.by_the_clock(TEXTS)}
        self.assertEqual(listed, sorted(named))

    def test_a_schedule_of_many_times_a_day_is_not_the_clocks(self):
        def text(cron):
            return f'on:\n  schedule:\n    - cron: "{cron}"\n'
        self.assertEqual(N.by_the_clock({"a": text("3-59/10 * * * *"), "b": text("43 2 * * *"), "c": text("17 4 * * 1"),
                                         "d": "on:\n  push:\n"}), {"b": True, "c": False})

    @staticmethod
    def long_daily_jobs():
        """(workflow, its jobs, the long job's condition) for each job that asks first."""
        light = S.load_budget(S.BUDGET.read_text(encoding="utf-8"))[0]["light_minutes"]
        for name, daily in N.by_the_clock(TEXTS).items():
            blocks = S.job_blocks(TEXTS[name])
            for block in blocks.values():
                if daily and (S.job_minutes(block) or 0) > light:
                    yield name, blocks, S.job_key(block, "if") or ""

    def test_a_long_daily_job_asks_whether_it_is_needed(self):
        found = list(self.long_daily_jobs())
        self.assertGreater(len(found), 1)
        for name, blocks, condition in found:
            self.assertIn("needs.ready.outputs.go", condition, name)
            self.assertIn(f"nightly.py needed {name} | tee -a \"$GITHUB_OUTPUT\"\n", blocks["ready"])

    def test_a_question_that_crashes_is_red_and_only_a_no_skips_the_job(self):
        """Without pipefail, which GitHub sets only for a named bash, tee would hide the crash."""
        for name, blocks, condition in self.long_daily_jobs():
            if "needs.ready.outputs.go" in condition:
                self.assertIn("needs.ready.outputs.go != 'false'", condition, name)
            self.assertRegex(blocks["ready"], r"\n        shell: bash( .*)?\n        run: python3 -B \.github/scripts/nightly\.py needed ", name)

    def test_the_watcher_acts_on_scheduled_runs_with_mains_own_script(self):
        text = TEXTS["nightly.yml"]
        self.assertEqual(S.events(text), {"workflow_run"})
        watch = S.job_blocks(text)["watch"]
        self.assertIn("github.event.workflow_run.event == 'schedule'", S.job_key(watch, "if"))
        self.assertIn("          ref: main\n", watch)


class Command(unittest.TestCase):
    def test_needed_prints_one_output_line(self):
        out = io.StringIO()
        with mock.patch.object(N, "needed", return_value=False), contextlib.redirect_stdout(out), \
                mock.patch.dict("os.environ", {"GH_REPO": "o/r", "GITHUB_SHA": "a" * 40}):
            self.assertEqual(N.main(["nightly.py", "needed", NAME]), 0)
        self.assertEqual(out.getvalue(), "go=false\n")


if __name__ == "__main__":
    unittest.main()
