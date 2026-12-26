"""Tests for the files of fork-changes/ that fork_changes.py reads with the list,
on throwaway Git repositories (nothing here reads the real list)."""
import contextlib
import io
import json
import subprocess
import tempfile
import unittest
from pathlib import Path

import fork_changes as F


def git(cwd, *args, ok=True):
    return subprocess.run(["git", *args], cwd=cwd, check=ok, capture_output=True).returncode


def row(path, why, change="edited"):
    return "  - " + json.dumps({"path": path, "change": change, "why": why}) + "\n"


HEAD = "# The list.\nrules:\n  one: a rule\nfiles:\n"


class Parts(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        git(self.dir, "init", "-q", "-b", "main")
        git(self.dir, "config", "user.email", "t@example.invalid")
        git(self.dir, "config", "user.name", "t")
        for name in ("a.txt", "b.txt", "c.txt"):
            (self.dir / name).write_text(name + "\n")
        self.commit("upstream")
        git(self.dir, "tag", "upstream")
        (self.dir / "a.txt").write_text("ours\n")
        (self.dir / F.LIST).write_text(HEAD + row("a.txt", "first"))
        self.commit("fork")

    def tearDown(self):
        self.tmp.cleanup()

    def commit(self, message):
        git(self.dir, "add", "-A")
        git(self.dir, "commit", "-qm", message)

    def part(self, name, text):
        (self.dir / F.PARTS).mkdir(exist_ok=True)
        (self.dir / F.PARTS / name).write_text(text)

    def check(self, arg="upstream"):
        """(exit code, what was printed) of the check on the throwaway repository."""
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = F.run(arg, self.dir)
        return code, out.getvalue()

    def test_a_row_in_a_file_of_the_folder_counts_like_a_row_of_the_list(self):
        (self.dir / "b.txt").write_text("ours\n")
        self.commit("edit b")
        code, said = self.check()
        self.assertEqual(code, 1)
        self.assertIn("b.txt differs from upstream but has no row", said)
        self.part("edit-b.yaml", "# Why b changed.\nfiles:\n" + row("b.txt", "second"))
        self.commit("say why")
        code, said = self.check()
        self.assertEqual((code, said), (0, "fork-changes: 2 upstream files changed, 2 rows, 1 files in fork-changes/\n"))

    def test_a_row_for_a_file_that_no_longer_differs_is_refused_in_the_folder_too(self):
        self.part("stale.yaml", "files:\n" + row("c.txt", "was changed once"))
        self.commit("stale")
        code, said = self.check()
        self.assertEqual(code, 1)
        self.assertIn("c.txt has a row but no longer differs from upstream", said)

    def test_a_reason_the_list_already_gives_is_refused_and_the_message_names_the_file(self):
        self.part("again.yaml", "files:\n" + row("a.txt", "more") + row("a.txt", "first"))
        self.commit("again")
        code, said = self.check()
        self.assertEqual(code, 1)
        self.assertIn("a.txt has a row (fork-changes/again.yaml line 3) that repeats a reason", said)

    def test_a_line_the_reader_would_skip_is_refused(self):
        good = "# a comment\n\nfiles:\n" + row("a.txt", "more")
        self.assertEqual(F.part_problems("p", good), [])
        self.assertEqual(len(F.part_problems("p", "files:\n" + row("a.txt", "more").lstrip())), 1)   # not indented
        self.assertEqual(len(F.part_problems("p", "files:\n  - {not json}\n")), 1)
        self.assertEqual(len(F.part_problems("p", "files:\n  - [\"a.txt\"]\n")), 1)
        self.assertEqual(len(F.part_problems("p", "rules:\n  x: y\nfiles:\n" + row("a.txt", "more"))), 1)
        self.assertEqual(len(F.part_problems("p", "# only a comment\n")), 1)
        (self.dir / "b.txt").write_text("ours\n")
        self.part("bad.yaml", "files:\n" + row("b.txt", "second") + "other: 1\n")
        self.commit("bad")
        code, said = self.check()
        self.assertEqual(code, 1)
        self.assertIn("fork-changes/bad.yaml line 3 is not a row", said)

    def test_tidy_takes_a_repeated_reason_out_of_the_file_that_said_it_second(self):
        self.part("again.yaml", "files:\n" + row("a.txt", "first; mine") + row("a.txt", "first"))
        before = (self.dir / F.LIST).read_text()
        code, said = self.check("--tidy")
        self.assertEqual((code, said), (0, "fork-changes: removed 1 rows that only repeated a reason\n"))
        self.assertEqual((self.dir / F.LIST).read_text(), before)
        self.assertEqual((self.dir / F.PARTS / "again.yaml").read_text(), "files:\n" + row("a.txt", "mine"))
        self.commit("tidied")
        self.assertEqual(self.check()[0], 0)

    def test_two_pull_requests_with_a_file_each_merge_where_two_that_add_to_the_list_conflict(self):
        def branch(name, path, in_a_part):
            git(self.dir, "switch", "-q", "-c", name, "main")
            (self.dir / path).write_text("ours\n")
            if in_a_part:
                self.part(name + ".yaml", "files:\n" + row(path, "why " + name))
            else:
                with open(self.dir / F.LIST, "a") as f:
                    f.write(row(path, "why " + name))
            self.commit(name)

        branch("list-b", "b.txt", False)
        branch("list-c", "c.txt", False)
        self.assertNotEqual(git(self.dir, "merge", "-q", "--no-edit", "list-b", ok=False), 0)
        git(self.dir, "merge", "--abort")
        branch("part-b", "b.txt", True)
        branch("part-c", "c.txt", True)
        self.assertEqual(git(self.dir, "merge", "-q", "--no-edit", "part-b", ok=False), 0)
        code, said = self.check()
        self.assertEqual((code, said), (0, "fork-changes: 3 upstream files changed, 3 rows, 2 files in fork-changes/\n"))


if __name__ == "__main__":
    unittest.main()
