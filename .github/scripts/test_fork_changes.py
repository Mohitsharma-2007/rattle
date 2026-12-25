"""Tests for fork_changes.py, on a throwaway Git repository."""
import contextlib
import io
import subprocess
import tempfile
import unittest
from pathlib import Path

import fork_changes as F


def git(cwd, *args):
    subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True)


class OnARepo(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        git(self.dir, "init", "-q", "-b", "main")
        git(self.dir, "config", "user.email", "t@example.invalid")
        git(self.dir, "config", "user.name", "t")
        git(self.dir, "config", "diff.renames", "true")
        for name in ("a.txt", "b.txt", "old.txt", "link"):
            (self.dir / name).write_text(name + "\n" * 20)
        git(self.dir, "add", "-A")
        git(self.dir, "commit", "-qm", "upstream")
        git(self.dir, "tag", "upstream")

    def tearDown(self):
        self.tmp.cleanup()

    def commit(self):
        git(self.dir, "add", "-A")
        git(self.dir, "commit", "-qm", "fork")
        return F.changed_files("upstream", cwd=self.dir)

    def test_edit_delete_rename_and_typechange_are_all_seen(self):
        (self.dir / "a.txt").write_text("changed\n")
        (self.dir / "b.txt").unlink()
        git(self.dir, "mv", "old.txt", "new.txt")
        (self.dir / "link").unlink()
        (self.dir / "link").symlink_to("a.txt")
        (self.dir / "added.txt").write_text("fork's own\n")
        changed = self.commit()
        # The rename is listed under the upstream name alone, even with
        # diff.renames on; the added file and the new name need no row.
        self.assertEqual(changed, {"a.txt": "M", "b.txt": "D", "old.txt": "D", "link": "T"})

    def test_untouched_fork_has_nothing(self):
        (self.dir / "added.txt").write_text("x\n")
        self.assertEqual(self.commit(), {})

    def test_a_clean_merge_is_compared_and_a_conflict_is_refused(self):
        # Upstream edits a.txt while the fork deletes it: a delete/modify conflict.
        git(self.dir, "checkout", "-q", "-b", "up")
        (self.dir / "a.txt").write_text("upstream changed\n")
        git(self.dir, "commit", "-qam", "upstream edits a.txt")
        git(self.dir, "checkout", "-q", "main")
        (self.dir / "a.txt").unlink()
        git(self.dir, "add", "-A")
        git(self.dir, "commit", "-qm", "fork deletes a.txt")
        # A clean merge still gives the diff.
        self.assertEqual(F.changed_files("upstream", cwd=self.dir), {"a.txt": "D"})
        # The conflicted tree keeps upstream's a.txt, so a diff against it would
        # hide the deletion: changed_files refuses it.
        self.assertIsNone(F.changed_files("up", cwd=self.dir))
        (self.dir / "FORK-CHANGES.yaml").write_text("files:\n")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(F.run("up", self.dir), 1)
        printed = out.getvalue()
        self.assertIn("::error file=FORK-CHANGES.yaml::", printed)
        self.assertIn("conflicts", printed)
        self.assertNotIn("differs from upstream", printed)


class CrissCross(unittest.TestCase):
    """Two merge bases: a three-dot diff reads one of them and can hide a fork change."""

    def test_a_change_hidden_by_two_merge_bases_is_seen(self):
        from test_automerge_gate import criss_cross, git as git_env
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            git_env(d, "init", "-q", "-b", "main")
            core = "antt/crates/antt-core/src/lib.rs"
            (d / core).parent.mkdir(parents=True)
            (d / core).write_text("pub fn core() {}\n")
            (d / "docs").mkdir()
            git_env(d, "add", "-A")
            git_env(d, "commit", "-qm", "upstream")
            self.assertEqual(criss_cross(d), core)
            git_env(d, "checkout", "-q", "evil")
            # The merge base a three-dot diff picks does not show it; the merge does.
            self.assertNotIn(core, git_env(d, "diff", "--name-only", "main...HEAD").decode().split())
            self.assertEqual(F.changed_files("main", cwd=d), {core: "M"})


class Problems(unittest.TestCase):
    changed = {"a": "M", "gone": "D", "moved": "D"}
    good = {"a": ("edited", "why"), "gone": ("deleted", "why"), "moved": ("renamed to `b`", "why")}

    def test_a_matching_list_passes(self):
        self.assertEqual(F.problems(self.changed, self.good), [])

    def test_missing_row(self):
        listed = dict(self.good)
        del listed["a"]
        self.assertEqual(F.problems(self.changed, listed), ["a differs from upstream but has no row"])

    def test_stale_row(self):
        listed = dict(self.good, extra=("edited", "why"))
        self.assertEqual(len(F.problems(self.changed, listed)), 1)
        self.assertIn("extra has a row", F.problems(self.changed, listed)[0])

    def test_empty_reason(self):
        listed = dict(self.good, a=("edited", ""))
        self.assertEqual(F.problems(self.changed, listed), ["a has no reason in its why"])

    def test_change_cell_must_match_the_diff(self):
        self.assertEqual(len(F.problems(self.changed, dict(self.good, gone=("edited", "w")))), 1)
        self.assertEqual(len(F.problems(self.changed, dict(self.good, a=("deleted", "w")))), 1)

    HEAD = "files:\n"

    @staticmethod
    def row(path, why, change="edited"):
        import json
        return "  - " + json.dumps({"path": path, "change": change, "why": why}) + "\n"

    def test_a_file_may_have_several_rows_and_every_reason_counts(self):
        text = self.HEAD + self.row("a.rs", "first") + self.row("b.rs", "other") + self.row("a.rs", "second")
        self.assertEqual(F.row_problems(text), [])
        self.assertEqual(F.rows(text)["a.rs"], ("edited", "first; second"))

    def test_a_reason_said_twice_for_one_file_is_refused(self):
        # What a merge leaves when two pull requests each rewrote the same row.
        text = self.HEAD + self.row("a.rs", "first") + self.row("a.rs", "first; mine") + self.row("a.rs", "first; yours")
        found = F.row_problems(text)
        self.assertEqual(len(found), 2, found)
        self.assertIn("repeats a reason", found[0])
        self.assertEqual(F.row_problems(self.HEAD + self.row("a.rs", "first") + self.row("b.rs", "first")), [])

    def test_tidy_says_each_reason_once_and_loses_none(self):
        text = (self.HEAD + self.row("a.rs", "first") + self.row("a.rs", "first; mine")
                + self.row("a.rs", "first") + self.row("a.rs", "first; yours"))
        after = F.tidy(text)
        self.assertEqual(after, self.HEAD + self.row("a.rs", "first") + self.row("a.rs", "mine") + self.row("a.rs", "yours"))
        self.assertEqual(F.row_problems(after), [])
        self.assertEqual(F.tidy(after), after)

    def test_rows_of_one_file_must_agree_on_the_change(self):
        text = self.HEAD + self.row("a.rs", "first") + self.row("a.rs", "second", change="deleted")
        self.assertIn("a.rs has rows that disagree on its change: 'edited' and 'deleted'", F.row_problems(text))

    def test_the_real_table_says_each_reason_once(self):
        self.assertEqual(F.row_problems((F.ROOT / F.LIST).read_text(encoding="utf-8")), [])

    def test_rows_reads_the_real_table(self):
        listed = F.rows((F.ROOT / F.LIST).read_text())
        self.assertIn("NOTICE", listed)
        self.assertTrue(all(why for _, why in listed.values()))


if __name__ == "__main__":
    unittest.main()
