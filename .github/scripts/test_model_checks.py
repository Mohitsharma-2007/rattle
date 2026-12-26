"""model_checks.py: a model passes only when its build passes and a planted bug fails a test."""
import contextlib
import io
import unittest

import model_checks as m


def answers(*given):
    """A stand-in for run() that gives these results in turn."""
    left = list(given)

    def run(command, folder):
        return left.pop(0)

    return run


class Errors(unittest.TestCase):
    def test_an_error_in_another_folder_with_the_same_name_is_seen(self):
        said = "error: ././test/A64/Exec.lean:1:1: false\n"
        self.assertEqual(m.seen_elsewhere(said, "A64/Exec.lean"), ["test/A64/Exec.lean"])

    def test_an_error_in_the_planted_file_with_a_prefix_is_not_seen(self):
        said = "error: ././A64/Exec.lean:47:3: no\n"
        self.assertEqual(m.seen_elsewhere(said, "A64/Exec.lean"), [])


@unittest.skipUnless((m.ROOT / "arm64-model").exists(), "ci_controls.py runs a copy of .github/ alone")
class Models(unittest.TestCase):
    def check(self, *given):
        with contextlib.redirect_stdout(io.StringIO()):
            return m.check("arm64-model", answers(*given))

    def test_a_test_that_sees_the_bug_passes(self):
        self.assertEqual(self.check((0, ""), (1, "error: test/A64Test/Flags.lean:29:69: false\n")), [])

    def test_a_model_that_does_not_build_is_named(self):
        self.assertIn("lake build ended with 1", self.check((1, "error: A64/Exec.lean:3:1: no"))[0])

    def test_a_bug_that_no_test_sees_is_refused(self):
        self.assertIn("still passes", self.check((0, ""), (0, ""))[0])

    def test_a_plant_that_only_breaks_its_own_file_is_refused(self):
        self.assertIn("no other file saw it", self.check((0, ""), (1, "error: A64/Exec.lean:47:3: no\n"))[0])

    def test_an_error_in_another_folder_with_the_same_name_is_detected(self):
        self.assertEqual(self.check((0, ""), (1, "error: ././test/A64/Exec.lean:1:1: false\n")), [])

    def test_every_plant_finds_its_line_once(self):
        for name, (build, _, (file, old, new)) in m.MODELS.items():
            text = (m.ROOT / build / file).read_text(encoding="utf-8")
            self.assertNotEqual(m.plant(text, old, new), text, name)

    def test_a_plant_whose_line_moved_is_an_error(self):
        with self.assertRaises(ValueError):
            m.plant("a = 1\n", "a = 2", "a = 3")


if __name__ == "__main__":
    unittest.main()
