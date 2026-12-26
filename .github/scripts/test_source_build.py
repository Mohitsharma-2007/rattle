# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""source_build.py takes a compiler only from a passed run of this repository for exactly that commit."""
import re
import unittest
from pathlib import Path

import source_build as S

REPO, COMMIT = "o/r", "1" * 40
WORKFLOWS = Path(__file__).resolve().parents[1] / "workflows"


def run(number, **changes):
    return {"id": number, "event": "workflow_dispatch", "conclusion": "success", "head_sha": COMMIT,
            "head_repository": {"full_name": REPO}} | changes


def files(*names, expired=False):
    return [{"name": name, "expired": expired} for name in names]


class Held(unittest.TestCase):
    def held(self, artifacts):
        def api(path):
            self.assertEqual(path, f"repos/{REPO}/actions/runs/7/artifacts?per_page=100")
            return {"artifacts": artifacts}
        return S.held(REPO, run(7), api)

    def test_a_run_says_which_compilers_it_has_and_how_they_were_made(self):
        source, last = {"from source": f"rattle-{COMMIT}"}, {"by last-compiler.yml": "compiler"}
        self.assertEqual(self.held(files("stage1", f"rattle-{COMMIT}", f"rattle-{COMMIT}-again")), source)
        self.assertEqual(self.held(files("compiler")), last)
        self.assertEqual(list(self.held(files("compiler", f"rattle-{COMMIT}")).items()), [*source.items(), *last.items()])

    def test_what_is_gone_or_of_another_commit_is_not_there(self):
        self.assertEqual(self.held([]), {})
        self.assertEqual(self.held(files("compiler", f"rattle-{COMMIT}", expired=True)), {})
        self.assertEqual(self.held(files("rattle-" + "2" * 40, "stage1")), {})


class Find(unittest.TestCase):
    def find(self, runs, artifacts):
        def api(path):
            if "/workflows/" in path:
                self.assertIn(f"/bootstrap.yml/runs?head_sha={COMMIT}&status=success", path)
                return {"workflow_runs": runs}
            return {"artifacts": artifacts.get(int(re.search(r"/runs/(\d+)/artifacts", path)[1]), [])}
        return S.source_build(REPO, COMMIT, api)

    def test_the_newest_run_that_still_has_its_compiler(self):
        there, gone = files(f"rattle-{COMMIT}"), files(f"rattle-{COMMIT}", expired=True)
        self.assertEqual(self.find([run(4), run(3), run(2), run(1)], {3: gone, 2: there, 1: there}), 2)
        self.assertIsNone(self.find([run(4), run(3)], {3: gone}))
        self.assertIsNone(self.find([], {}))

    def test_a_compiler_that_was_not_built_from_source_is_passed_over(self):
        self.assertIsNone(self.find([run(1)], {1: files("compiler")}))

    def test_a_run_that_does_not_count_is_passed_over(self):
        for change in ({"conclusion": "failure"}, {"conclusion": None}, {"head_sha": "2" * 40}, {"event": "pull_request"},
                       {"head_repository": {"full_name": "fork/r"}}, {"head_repository": None}):
            self.assertIsNone(self.find([run(1, **change)], {1: files(f"rattle-{COMMIT}")}), change)

    def test_a_short_id_is_refused(self):
        with self.assertRaisesRegex(ValueError, "not the full id"):
            S.source_build(REPO, "1234567", None)


class Workflow(unittest.TestCase):
    def test_the_workflows_keep_each_compiler_under_the_name_that_is_looked_for(self):
        def kept(workflow, name, folder=""):
            step = rf"actions/upload-artifact@.*\n        with:\n          name: {re.escape(name)}\n          path: {re.escape(folder)}rattle/build/rattle\n"
            self.assertRegex((WORKFLOWS / workflow).read_text(), step)
        kept("bootstrap.yml", S.MADE["from source"].format(commit="${{ github.sha }}") + "${{ matrix.suffix }}", "${{ matrix.folder }}/")
        self.assertIn('            suffix: ""\n', (WORKFLOWS / "bootstrap.yml").read_text())
        kept("last-compiler.yml", S.MADE["by last-compiler.yml"])
        self.assertIn("    uses: ./.github/workflows/last-compiler.yml\n", (WORKFLOWS / "bootstrap.yml").read_text())

    def test_the_cache_and_the_build_are_only_for_a_commit_without_one(self):
        text = (WORKFLOWS / "last-compiler.yml").read_text()
        self.assertRegex(text, r"run-id: \$\{\{ steps\.source\.outputs\.run \}\}\n")
        self.assertRegex(text, r"name: Restore the last compiler\n        id: compiler\n        if: steps\.source\.outputs\.run == ''\n")
        self.assertRegex(text, r"name: Stages 0 to 5\n        if: steps\.found\.outputs\.from == ''\n")


if __name__ == "__main__":
    unittest.main()
