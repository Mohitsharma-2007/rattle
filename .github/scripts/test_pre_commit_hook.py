# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The pre-commit hook lints the staged workflows, not the working tree."""
import os
import shutil
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ".github/workflows/ci.yml"
GOOD = "name: ci\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n"
BROKEN = GOOD.replace("jobs:\n", "jobs:\n  broken\n")


class Hook(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name)
        self.root, bin_dir = base / "repo", base / "bin"
        self.root.mkdir()
        bin_dir.mkdir()
        self.env = dict(os.environ, PATH=f"{bin_dir}:{os.environ.get('PATH', '')}",
                        GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull,
                        GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
                        GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid")
        self.fake_actionlint(bin_dir / "actionlint")
        tools = self.root / "tools/hooks"
        tools.mkdir(parents=True)
        shutil.copy2(ROOT / "tools/hooks/pre-commit", tools / "pre-commit")
        shutil.copy2(ROOT / "tools/no-core-in-checkout.sh", self.root / "tools/no-core-in-checkout.sh")
        self.git("init", "-q", "-b", "main")
        self.git("config", "core.hooksPath", "tools/hooks")
        self.write_workflow(GOOD)
        self.git("add", WORKFLOW)
        self.git("commit", "-qm", "base")
        self.base = self.git("rev-parse", "HEAD")

    def fake_actionlint(self, path):
        path.write_text(
            "#!/bin/sh\n"
            "if [ ! -e .git ]; then\n"
            "  echo \"fake actionlint: no project was found in any parent directories of '$PWD'\" >&2\n"
            "  exit 3\n"
            "fi\n"
            "if grep -q '^  broken' .github/workflows/ci.yml 2>/dev/null; then\n"
            "  echo 'fake actionlint: the staged workflow is broken' >&2\n"
            "  exit 1\n"
            "fi\n"
            "if [ -e outside.txt ]; then\n"
            "  echo 'fake actionlint: a file outside .github was exported' >&2\n"
            "  exit 1\n"
            "fi\n"
            "exit 0\n",
            encoding="utf-8")
        path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.root, env=self.env, check=True,
                              capture_output=True, text=True).stdout.strip()

    def write_workflow(self, text):
        path = self.root / WORKFLOW
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def commit(self):
        return subprocess.run(["git", "commit", "-qm", "change"], cwd=self.root, env=self.env,
                              capture_output=True, text=True)

    def test_a_staged_broken_workflow_is_refused_when_only_the_working_copy_is_repaired(self):
        self.write_workflow(BROKEN)
        self.git("add", WORKFLOW)
        self.write_workflow(GOOD)
        done = self.commit()
        self.assertNotEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertIn("fake actionlint: the staged workflow is broken", done.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD"), self.base)

    def test_a_staged_broken_workflow_marked_skip_worktree_is_refused(self):
        self.write_workflow(BROKEN)
        self.git("add", WORKFLOW)
        self.git("update-index", "--skip-worktree", "--", WORKFLOW)
        done = self.commit()
        self.assertNotEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertIn("fake actionlint: the staged workflow is broken", done.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD"), self.base)

    def test_a_staged_good_workflow_passes_when_the_working_copy_is_broken(self):
        self.write_workflow(GOOD + "# staged change\n")
        self.git("add", WORKFLOW)
        self.write_workflow(BROKEN)
        done = self.commit()
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertNotEqual(self.git("rev-parse", "HEAD"), self.base)

    def test_only_files_under_github_are_exported_for_actionlint(self):
        (self.root / "outside.txt").write_text("not for actionlint\n", encoding="utf-8")
        self.git("add", "outside.txt")
        self.write_workflow(GOOD + "# staged change\n")
        self.git("add", WORKFLOW)
        done = self.commit()
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertNotIn("outside .github", done.stderr)
        self.assertNotEqual(self.git("rev-parse", "HEAD"), self.base)


if __name__ == "__main__":
    unittest.main()
