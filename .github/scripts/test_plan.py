# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""plan.py: one order of work, and nothing open left on a closed issue."""

import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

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


class Plan(unittest.TestCase):
    def found(self, closed=(), closing=(), **files):
        texts = {"PLAN.yaml": PLAN, "ROADMAP.yaml": ROADMAP, "TODO.yaml": TODO, "FUNCTIONALITY-CHECKLIST.yaml": CHECKLIST}
        texts.update({name.replace("_", ".").replace("CHECKLIST", "FUNCTIONALITY-CHECKLIST"): text for name, text in files.items()})
        with TemporaryDirectory() as d:
            for name, text in texts.items():
                (Path(d) / name).write_text(text)
            return plan.problems(Path(d), set(closed), set(closing))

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

    def test_closing_keywords(self):
        self.assertEqual(plan.closes("Fixes #1, #2 and #3. resolved: #4\nCLOSED openrattleorg/rattle#5"), {1, 2, 3, 4, 5})
        self.assertEqual(plan.closes("See #6. Part of #7. Discloses #8? prefixes #9"), set())
        self.assertEqual(plan.closes(""), set())

    def test_the_real_files_pass(self):
        self.assertEqual(plan.problems(plan.ROOT), [])

    def test_the_real_plan_is_in_the_pull_request_check_and_the_daily_one(self):
        root = plan.ROOT / ".github/workflows"
        self.assertIn(tree_checks.script("plan.py", "--check"), [c.cmd for c in tree_checks.CHECKS])
        self.assertIn("PR_BODY: ${{ github.event.pull_request.body }}", (root / "antt.yml").read_text())
        self.assertIn("plan.py --check --issues", (root / "plan-drift.yml").read_text())


if __name__ == "__main__":
    unittest.main()
