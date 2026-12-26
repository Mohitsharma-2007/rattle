# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""plan.py: one order of work, and nothing open left on a closed issue."""

import contextlib
import io
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import plan  # noqa: E402
import tree_checks  # noqa: E402

PLAN = """schema: plan
goals:
  - issue: 10
    goal: First.
  - issue: 20
    goal: Second.
rules:
  - A rule.
"""
ROADMAP = """schema: roadmap-v1
body:
  intro:
  - text
  later:
  - text
"""
TODO = """schema: todo
items:
- id: a-chore
  task: Do the thing (#30) and then
    the rest
  done_when:
    command: test -f x
"""
CHECKLIST = """schema: functionality-checklist-v1
meta:
  areas: [backend]
  allowed_states:
    - "Yes"
    - "No"
rows:
  - id: open-row
    area: backend
    feature: "Open"
    rust: "x"
    openrattle: "No"
    issue: 40
  - id: done-row
    area: backend
    feature: "Done"
    rust: "x"
    openrattle: "Yes"
    issue: 50
"""


def written(folder, **files):
    """The folder, with the files of a plan in it; PLAN_yaml=TEXT and the like replace one."""
    texts = {"PLAN.yaml": PLAN, "ROADMAP.yaml": ROADMAP, "TODO.yaml": TODO, "FUNCTIONALITY-CHECKLIST.yaml": CHECKLIST}
    texts.update({name.replace("_", ".").replace("CHECKLIST", "FUNCTIONALITY-CHECKLIST"): text for name, text in files.items()})
    for name, text in texts.items():
        (Path(folder) / name).write_text(text)
    return Path(folder)


class Plan(unittest.TestCase):
    def found(self, closed=(), closing=(), **files):
        with TemporaryDirectory() as d:
            return plan.problems(written(d, **files), set(closed), set(closing))

    def test_a_good_plan_passes(self):
        self.assertEqual(self.found(), [])

    def test_the_order_is_the_order_of_the_file(self):
        self.assertEqual(plan.plan_goals(PLAN), [(10, "First."), (20, "Second.")])

    def test_a_goal_needs_an_issue(self):
        found = self.found(PLAN_yaml=PLAN.replace("  - issue: 20\n    goal", "  - goal"))
        self.assertTrue(any("names no issue number" in p for p in found), found)

    def test_an_issue_is_a_goal_once(self):
        found = self.found(PLAN_yaml=PLAN.replace("issue: 20", "issue: 10"))
        self.assertTrue(any("named twice" in p for p in found), found)

    def test_the_roadmap_sets_no_order_of_current_work(self):
        found = self.found(ROADMAP_yaml=ROADMAP.replace("  later:", "  now-next-8-weeks:\n  - text\n  later:"))
        self.assertTrue(any("now-next-8-weeks orders current work" in p for p in found), found)

    def test_a_chore_names_its_issue(self):
        found = self.found(TODO_yaml=TODO.replace(" (#30)", ""))
        self.assertTrue(any("a-chore names no issue" in p for p in found), found)

    def test_an_issue_in_a_later_field_is_not_the_tasks(self):
        found = self.found(TODO_yaml=TODO.replace(" (#30)", "").replace("test -f x", "gh issue view #30"))
        self.assertTrue(any("a-chore names no issue" in p for p in found), found)

    def test_nothing_open_points_at_a_closed_issue(self):
        found = self.found(closed={10, 30, 40, 50})
        self.assertEqual(len(found), 3, found)  # the goal, the chore, the open row; never the finished row
        self.assertTrue(all("which is closed" in p for p in found), found)
        self.assertFalse(any("done-row" in p for p in found), found)

    def test_a_pull_request_that_closes_an_issue_settles_its_rows(self):
        found = self.found(closing=plan.closes("Adds the thing.\n\nCloses #40."))
        self.assertEqual(len(found), 1, found)
        self.assertIn("open-row points at #40, which this pull request closes", found[0])
        self.assertEqual(self.found(closing=plan.closes("Part of #40; closes #50")), [])

    def test_a_commit_closes_an_issue_like_the_description_does(self):
        # Four commits of 24 Dec 2026 said "Closes #N", their pull requests did not, and seven open rows lost their issue.
        with TemporaryDirectory() as d:
            def git(*args):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@localhost", *args], cwd=d, check=True, capture_output=True)
            git("init", "--quiet")
            for message in ("Before\n\nCloses #10", "Add the thing\n\nCloses #40.", "Tidy up"):
                git("commit", "--quiet", "--allow-empty", "-m", message)
            self.assertEqual(plan.closes(plan.messages("HEAD~2..HEAD", Path(d))), {40})

    def test_the_command_reads_the_commits_it_is_given(self):
        with TemporaryDirectory() as d, mock.patch.object(plan, "ROOT", written(d)), \
                mock.patch.object(plan, "messages", {"a..b": "Closes #40"}.get), mock.patch.dict("os.environ", PR_BODY=""), \
                contextlib.redirect_stderr(io.StringIO()) as said, contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(plan.main(["--check"]), 0)
            self.assertEqual(plan.main(["--check", "--commits", "a..b"]), 1)
        self.assertIn("open-row points at #40, which this pull request closes", said.getvalue())

    def test_closing_keywords(self):
        self.assertEqual(plan.closes("Fixes #1, #2 and #3. resolved: #4\nCLOSED openrattleorg/rattle#5"), {1, 2, 3, 4, 5})
        self.assertEqual(plan.closes("See #6. Part of #7. Discloses #8? prefixes #9"), set())
        self.assertEqual(plan.closes(""), set())

    def test_the_real_files_pass(self):
        self.assertEqual(plan.problems(plan.ROOT), [])

    def test_the_real_plan_is_in_the_pull_request_check_and_the_daily_one(self):
        root = plan.ROOT / ".github/workflows"
        self.assertIn((tree_checks.script("plan.py", "--check"), ("--commits", "{base}..HEAD")),
                      [(c.cmd, c.with_base) for c in tree_checks.CHECKS])
        self.assertIn("PR_BODY: ${{ github.event.pull_request.body }}", (root / "antt.yml").read_text())
        self.assertIn("plan.py --check --issues", (root / "plan-drift.yml").read_text())


if __name__ == "__main__":
    unittest.main()
