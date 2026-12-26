"""keep_both.py keeps two additions at one place, and nothing else."""
import contextlib
import io
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

import keep_both

HEAD, BASE, MIDDLE, END = "<<<<<<< a\n", "||||||| b\n", "=======\n", ">>>>>>> c\n"


class Resolve(unittest.TestCase):
    def test_two_added_rows_both_stay(self):
        text = "x\n" + HEAD + "one\n" + BASE + MIDDLE + "two\n" + END + "y\n"
        self.assertEqual(keep_both.resolve(text), "x\none\ntwo\ny\n")

    def test_an_edit_of_the_same_row_is_left_as_a_conflict(self):
        text = HEAD + "row, mine\n" + BASE + "row\n" + MIDDLE + "row, yours\n" + END
        self.assertIsNone(keep_both.resolve(text))

    def test_one_edit_among_additions_leaves_all_of_it(self):
        added = HEAD + "one\n" + BASE + MIDDLE + "two\n" + END
        self.assertIsNone(keep_both.resolve(added + HEAD + BASE + "gone\n" + MIDDLE + "changed\n" + END))

    def test_a_row_both_sides_added_stays_once(self):
        text = HEAD + "one\ntwo\n" + BASE + MIDDLE + "two\nthree\n" + END
        self.assertEqual(keep_both.resolve(text), "one\ntwo\nthree\n")

    def test_lines_that_look_alike_stay_in_a_program(self):
        text = HEAD + "(\n1,\n),\n" + BASE + MIDDLE + "(\n2,\n),\n" + END
        self.assertEqual(keep_both.resolve(text, by_line=False), "(\n1,\n),\n(\n2,\n),\n")

    def test_a_conflict_without_the_common_version_is_no_addition(self):
        self.assertIsNone(keep_both.resolve(HEAD + "one\n" + MIDDLE + "two\n" + END))

    def test_a_conflict_that_does_not_end_is_refused(self):
        self.assertIsNone(keep_both.resolve(HEAD + "one\n" + BASE + MIDDLE + "two\n"))


class InAMerge(unittest.TestCase):
    def merge(self, path, base, ours, theirs):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)

        def git(*args, check=True):
            return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.org", *args], cwd=folder.name,
                                  env=env, check=check, capture_output=True, text=True).stdout

        def put(text):
            (Path(folder.name) / path).parent.mkdir(exist_ok=True)
            (Path(folder.name) / path).write_text(text)
            git("add", "-A")
            git("commit", "-q", "-m", "m")
        git("init", "-q", "-b", "main")
        put(base)
        git("switch", "-q", "-c", "topic")
        put(ours)
        git("switch", "-q", "main")
        put(theirs)
        git("switch", "-q", "topic")
        git("merge", "main", check=False)
        here = os.getcwd()
        os.chdir(folder.name)
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                code = keep_both.main([path])
        finally:
            os.chdir(here)
        return code, (Path(folder.name) / path).read_text(), git("diff", "--name-only", "--diff-filter=U").split()

    def test_a_merge_with_two_added_rows_goes_on(self):
        got = self.merge("stack/test.sh", "a\nz\n", "a\nmine\nz\n", "a\nyours\nz\n")
        self.assertEqual(got, (0, "a\nmine\nyours\nz\n", []))

    def test_a_merge_with_a_changed_row_stays_stopped(self):
        code, text, left = self.merge("NAMING.yaml", "a\nz\n", "a\nmine\n", "a\nyours\n")
        self.assertEqual((code, left), (1, ["NAMING.yaml"]))
        self.assertIn("<<<<<<<", text)

    def test_rows_that_do_not_fit_together_stay_stopped(self):
        code, _, left = self.merge("stack/controls.py", "R = [\n]\n", "R = [\n    (1,\n]\n", "R = [\n    2)),\n]\n")
        self.assertEqual((code, left), (1, ["stack/controls.py"]))

    def test_no_other_file_is_touched(self):
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(keep_both.main(["stack/db/src/lib.rs"]), 2)


if __name__ == "__main__":
    unittest.main()
