"""Unit tests for how ci_controls.py reads a finished test run."""

import subprocess
import unittest

import ci_controls as C


def ended(code, stderr):
    return subprocess.CompletedProcess([], code, "", stderr)


class Verdict(unittest.TestCase):
    def test_tests_ended_from_outside_give_no_verdict(self):
        with self.assertRaises(SystemExit) as stop:
            C.verdict("test_x", ended(-9, "..F..."))
        self.assertIn("test_x was ended from outside by signal 9", str(stop.exception))

    def test_failures_errors_and_a_module_that_cannot_be_read_are_told_apart(self):
        self.assertEqual(C.verdict("test_x", ended(0, "OK")), (set(), set()))
        self.assertEqual(C.verdict("test_x", ended(1, "FAIL: test_a (test_x.T)\nERROR: test_b (test_x.T)\n")),
                         ({"test_a"}, {"test_b"}))
        fails, errors = C.verdict("test_x", ended(1, "SyntaxError: invalid syntax\n"))
        self.assertEqual(fails, set())
        self.assertIn("SyntaxError", errors.pop())


if __name__ == "__main__":
    unittest.main()
