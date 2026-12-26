# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""stack_browser.py: every browser test runs, a failure is red, and a test that cannot fail is found out."""
import contextlib
import io
import tempfile
import unittest
from pathlib import Path

import stack_browser as B

STACK = Path(__file__).resolve().parents[2] / "stack"
# A stand-in for a browser test: it passes while the app beside it has its handler.
CLICKS = "import pathlib, sys\napp = pathlib.Path(__file__).with_name('app.rs').read_text()\n" \
         "sys.exit(None if 'on-click' in app else 'the click did nothing')\n"
PLANT = ("a/test.py", "a/app.rs", "on-click", "", "the click did nothing")


class Run(unittest.TestCase):
    def main(self, *tests, plant=PLANT, **files):
        """(exit code, what was printed) for these tests; each keyword is a folder's test.py."""
        with tempfile.TemporaryDirectory() as tmp:
            stack = Path(tmp) / "stack"
            for folder, text in {"a": CLICKS, **files}.items():
                (stack / folder).mkdir(parents=True)
                (stack / folder / "test.py").write_text(text, encoding="utf-8")
            (stack / "a/app.rs").write_text("on-click", encoding="utf-8")
            said = io.StringIO()
            with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
                code = B.main(list(tests), stack, plant)
        return code, said.getvalue()

    def test_a_failed_test_is_red_and_the_ones_after_it_still_run(self):
        code, said = self.main("b/test.py", "c/test.py", b="raise SystemExit('no button')", c="print('c ran')")
        self.assertEqual(code, 1)
        for part in ("b/test.py: FAILED", "no button", "c/test.py: passed", "c ran", "failed: b/test.py\n"):
            self.assertIn(part, said)
        self.assertEqual(self.main("c/test.py", c="print('c ran')")[0], 0)

    def test_a_test_that_never_ends_is_a_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "test.py").write_text("import time\nprint('opened', flush=True)\ntime.sleep(60)\n", encoding="utf-8")
            passed, said = B.run(Path(tmp), "test.py", seconds=2)
        self.assertFalse(passed)
        self.assertIn("no result in 2 seconds", said)

    def test_no_test_named_is_an_error(self):
        self.assertEqual(self.main()[0], 2)

    def test_the_planted_bug_has_to_be_caught(self):
        code, said = self.main("a/test.py")
        self.assertEqual(code, 0, said)
        self.assertIn("planted bug: caught", said)

    def test_a_test_that_misses_the_planted_bug_is_red(self):
        code, said = self.main("a/test.py", plant=(*PLANT[:3], "on-click ", PLANT[4]))
        self.assertEqual(code, 1)
        self.assertIn("passes although a/app.rs lost its click handler", said)

    def test_a_failure_for_another_reason_does_not_count_as_caught(self):
        code, said = self.main("a/test.py", plant=(*PLANT[:4], "the page is blank"))
        self.assertEqual(code, 1)
        self.assertIn("does not say 'the page is blank'", said)

    def test_a_planted_bug_that_no_longer_fits_is_red(self):
        code, said = self.main("a/test.py", plant=(*PLANT[:2], "on-tap", *PLANT[3:]))
        self.assertEqual(code, 1)
        self.assertIn("occurs 0 times", said)

    def test_the_real_planted_bug_fits_the_real_example(self):
        test, file, old, new, reason = B.PLANTED
        self.assertEqual((STACK / file).read_text(encoding="utf-8").count(old), 1)
        self.assertNotIn(old, new)
        self.assertIn(reason, (STACK / test).read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
