"""Tests for first_proof.py's matching; the antt runs themselves are in antt.yml and macos-build.yml."""
import unittest

import first_proof as F


class Matching(unittest.TestCase):
    def test_timing_matches_any_time(self):
        self.assertEqual(F.missing(["x: done in 0.02 s"], "x: done in 13.5 s\n"), [])

    def test_ellipsis_matches_a_prefix_only(self):
        self.assertEqual(F.missing(["a, b; …"], "a, b; c d\n"), [])
        self.assertEqual(F.missing(["a, b; …"], "a, c; b\n"), ["a, b; …"])

    def test_a_changed_line_is_missing(self):
        self.assertEqual(F.missing(["4 admitted"], "3 admitted\n"), ["4 admitted"])

    def test_the_doc_has_every_section(self):
        text = F.DOC.read_text(encoding="utf-8")
        for heading, *_ in F.CASES:
            self.assertTrue(F.shown_output(text, heading), heading)
        self.assertEqual(F.blocks(text, "## 2.")[0], (F.PROJECT / F.LIB).read_text(encoding="utf-8").splitlines())


if __name__ == "__main__":
    unittest.main()
