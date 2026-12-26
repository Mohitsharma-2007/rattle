"""Tests for antt_std_check.py; the real antt runs in antt.yml, macos-build.yml and platforms.yml."""
import contextlib
import io
import subprocess
import unittest
from unittest import mock

import antt_std_check as A

ALL = "library `std`: 12 module(s) (12 unchanged, loaded from the cache)\n"


class Cached(unittest.TestCase):
    def test_every_module_from_the_cache_is_right(self):
        self.assertIsNone(A.problem(ALL))

    def test_a_module_checked_again_is_told(self):
        self.assertIn("every module", str(A.problem(ALL.replace("(12 un", "(11 un"))))

    def test_a_reworded_or_missing_line_is_told(self):
        self.assertIn("every module", A.problem("library std: fine\n"))

    def test_a_binary_that_does_not_know_its_build_is_told(self):
        self.assertIn("which build", A.problem(ALL + "cannot tell which build it is\n"))


class Runs(unittest.TestCase):
    def main(self, *runs):
        done = [subprocess.CompletedProcess([], code, stdout=text) for code, text in runs]
        with mock.patch.object(A.subprocess, "run", side_effect=done) as run, contextlib.redirect_stdout(io.StringIO()):
            return A.main(["antt"]), run.call_count

    def test_the_second_run_is_the_one_that_must_use_the_cache(self):
        self.assertEqual(self.main((0, "checked\n"), (0, ALL)), (0, 2))
        self.assertEqual(self.main((0, ALL), (0, "checked\n")), (1, 2))

    def test_a_failed_check_fails(self):
        self.assertEqual(self.main((1, "no\n")), (1, 1))
        self.assertEqual(self.main((0, "checked\n"), (1, ALL)), (1, 2))


if __name__ == "__main__":
    unittest.main()
