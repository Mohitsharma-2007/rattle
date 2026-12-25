"""Tests for model_declaration.py: an AI disclosure names the harness and the exact model."""
import subprocess
import tempfile
import unittest
from pathlib import Path

import model_declaration as M

TICKED = "## LLM use\n\n- [ ] No LLM was used.\n- [x] An LLM helped. Model(s): {} and what it did: code\n"
UNTICKED = "## LLM use\n\n- [x] No LLM was used.\n- [ ] An LLM helped. Model(s): <!-- e.g. x --> and what it did:\n"
DAY = "2026-12-23"


class Declarations(unittest.TestCase):
    def test_a_harness_and_a_versioned_model_pass(self):
        for good in ("Claude Code (claude-opus-5-5)", "Antigravity (gemini-4-neon)", "Codex CLI (gpt-5.2-codex)",
                     "Cursor (claude-sonnet-5-5)", "GitHub Copilot (gpt-5)"):
            self.assertIsNone(M.declaration_problem(good), good)

    def test_a_bare_tool_or_a_bare_model_fails(self):
        for bad in ("Antigravity", "anti gravity", "Claude", "Claude Opus 5.5", "ChatGPT", "an LLM",
                    "Antigravity (gemini)", "Cursor (auto)", "Claude Code (opus)", "Antigravity (4.0)",
                    "Cursor (latest)", "gemini-4-neon (gemini-4-neon)"):
            self.assertIsNotNone(M.declaration_problem(bad), bad)


class FullForm(unittest.TestCase):
    def test_surface_os_and_machine_are_named(self):
        for good in ("Claude Code CLI on macOS / Mac Studio M5 Ultra (claude-opus-5-5)",
                     "Claude Code desktop app on macOS 27.3 / MacBook Pro M5 (claude-opus-5-5)",
                     "Codex CLI on Linux / Ryzen 9 PC (gpt-5.2-codex)",
                     "Claude Code web app on Windows / cloud (claude-opus-5-5)"):
            self.assertIsNone(M.declaration_problem(good, True), good)
        for bad in ("Claude Code (claude-opus-5-5)", "Claude Code CLI (claude-opus-5-5)",
                    "Claude Code CLI on macOS (claude-opus-5-5)",
                    "Claude Code CLI on macOS / Mac Studio M5 Ultra 96 GB (claude-opus-5-5)",
                    "Claude Code CLI on macOS / MacBook Pro 36GB 1TB (claude-opus-5-5)",
                    "Claude Code CLI on macOS / cloud (claude-opus-5-5)"):
            self.assertIsNotNone(M.declaration_problem(bad, True), bad)

    def test_only_a_newer_pull_request_needs_it(self):
        body = TICKED.format("Claude Code (claude-opus-5-5)")
        self.assertEqual(M.problems(body, [], "2026-12-25T23:59:59Z"), [])
        self.assertTrue(M.problems(body, [], M.FULL_SINCE))


class Body(unittest.TestCase):
    def test_unticked_is_not_judged(self):
        self.assertIsNone(M.body_problems(UNTICKED))

    def test_ticked_needs_every_declaration_exact(self):
        self.assertEqual(M.body_problems(TICKED.format("Claude Code (claude-opus-5-5)")), [])
        self.assertEqual(M.body_problems(TICKED.format("Claude Code (claude-opus-5-5), Antigravity (gemini-4-neon)")), [])
        self.assertTrue(M.body_problems(TICKED.format("Antigravity")))
        self.assertTrue(M.body_problems(TICKED.format("Claude Code (claude-opus-5-5) and Antigravity")))
        self.assertTrue(M.body_problems(TICKED.format("<!-- e.g. Claude Opus 5.5 -->")))


class Commits(unittest.TestCase):
    def test_a_vague_assisted_by_fails(self):
        log = [("a" * 40, DAY, "x: y\n\nAssisted-by: Antigravity\n")]
        self.assertTrue(M.problems(TICKED.format("Antigravity (gemini-4-neon)"), log))

    def test_an_ai_co_author_needs_an_assisted_by(self):
        msg = "x: y\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n"
        body = TICKED.format("Claude Code (claude-opus-5-5)")
        self.assertTrue(M.problems(body, [("a" * 40, DAY, msg)]))
        ok = msg + "Assisted-by: Claude Code (claude-opus-5-5)\n"
        self.assertEqual(M.problems(body, [("a" * 40, DAY, ok)]), [])

    def test_an_ai_trailer_needs_the_box_ticked(self):
        log = [("a" * 40, DAY, "x: y\n\nAssisted-by: Claude Code (claude-opus-5-5)\n")]
        self.assertTrue(M.problems(UNTICKED, log))

    def test_a_human_co_author_needs_nothing(self):
        log = [("a" * 40, DAY, "x: y\n\nCo-authored-by: Bo <bo@example.org>\n")]
        self.assertEqual(M.problems(UNTICKED, log), [])

    def test_commits_before_the_rule_are_left_alone(self):
        log = [("a" * 40, "2026-12-01", "x: y\n\nAssisted-by: Antigravity\n")]
        self.assertEqual(M.problems(UNTICKED, log), [])


class MergeCommits(unittest.TestCase):
    """A trailer written only while merging is still read from the log."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "t")
        (self.dir / "a.txt").write_text("base\n")
        self.git("add", "-A")
        self.git("commit", "-qm", "base")
        self.base = self.git("rev-parse", "HEAD").strip()

    def tearDown(self):
        self.tmp.cleanup()

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.dir, check=True,
                              capture_output=True, text=True).stdout

    def test_a_trailer_only_in_a_merge_commit_is_seen(self):
        self.git("checkout", "-qb", "side")
        (self.dir / "a.txt").write_text("side\n")
        self.git("commit", "-qam", "side")
        self.git("checkout", "-q", "main")
        (self.dir / "a.txt").write_text("main\n")
        self.git("commit", "-qam", "main")
        merge = subprocess.run(["git", "merge", "--no-ff", "side"], cwd=self.dir,
                               capture_output=True, text=True)
        self.assertEqual(merge.returncode, 1, merge.stderr)
        (self.dir / "a.txt").write_text("resolved\n")
        self.git("add", "-A")
        self.git("commit", "-qm", "merge side\n\nAssisted-by: Antigravity\n")
        self.assertEqual(len(self.git("rev-list", "--parents", "-n", "1", "HEAD").split()), 3)
        log = list(M.commits(self.base, "HEAD", cwd=self.dir))
        self.assertTrue(any("Antigravity" in message for _, _, message in log), log)
        self.assertTrue(M.problems(UNTICKED, log))


if __name__ == "__main__":
    unittest.main()
