"""rattle/tests/checks/run.py finds the tests that the BUILD.bazel files name, and none of their failures is lost."""
import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "rattle/tests/checks"))

import run as checks  # noqa: E402

# Stands in for the compiler. A crate's source is the list of its tests, and a file that is refused is its own message.
COMPILER = """#!/usr/bin/env python3
import sys
from pathlib import Path

words = sys.argv[1:]
at = words.index("--output")
output = Path(words[at + 1])
del words[at:at + 2]
source = Path(words[-1])
if words[0] == "object" and output != Path("/dev/null"):
    output.write_text("")
elif words[0] == "object":
    sys.stderr.write(source.read_text())
    sys.exit(1 if "error" in source.read_text() else 0)
elif words[0] == "build":
    # For x86-64 it links the code that lies beside each interface, and makes none.
    extension = ".rto" if "--baseline" in words else ".rts"
    given = [Path(it.partition("=")[2].partition(",")[0]) for it in words if ".rti" in it]
    missing = [it.stem for it in given if "--target" not in words and "-O3" not in words and not it.with_suffix(extension).exists()]
    if missing:
        sys.exit(f"no {extension} of {missing}")
    output.write_text("")
else:
    output.write_text(source.read_text())
    if "--codegen-output" in words:
        Path(words[words.index("--codegen-output") + 1]).write_text("")
"""
# Stands in for bazel/run_tests.sh, which needs GNU's tools: the list says how each test ends.
RUN_TESTS = """cat "$3"
! grep -q FAILED "$3"
"""
CRATES = {
    "bazel/run_tests.sh": RUN_TESTS,
    "bazel/harness/plain.rt": "", "bazel/harness/with_io.rt": "",
    "library/core/BUILD.bazel": 'rattle_library(name = "core", uses_core = False)', "library/core/src/lib.rt": "",
    "library/std/BUILD.bazel": 'rattle_library(name = "std")', "library/std/src/lib.rt": "",
}
UNIT = 'load("//bazel:rules.bzl", "rattle_library", "rattle_test")\nrattle_library(name = "one")\nrattle_test(name = "run", crate = ":one")\n'
ERRORS = '[errors_test(name = name + "_test", src = name + ".rt", expected = name + ".stderr") for name in ["first", "second"]]\n'


class Checks(unittest.TestCase):
    def run_checks(self, files, *patterns):
        with tempfile.TemporaryDirectory() as folder:
            rattle, compiler = Path(folder, "rattle"), Path(folder, "compiler")
            for name, text in (CRATES | files).items():
                path = rattle / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            compiler.write_text(COMPILER)
            os.chmod(compiler, 0o755)
            said, summary = io.StringIO(), Path(folder, "summary")
            with contextlib.redirect_stdout(said):
                status = checks.main(["--summary", str(summary), str(compiler), str(Path(folder, "cache")), *(patterns or ["..."])], rattle)
            return status, said.getvalue(), summary.read_text()

    def test_what_passes_is_counted(self):
        status, _, summary = self.run_checks({
            "a/BUILD.bazel": UNIT, "a/src/lib.rt": "ok      adds\nok      subtracts\n",
            "b/BUILD.bazel": ERRORS, "b/first.rt": "error 1", "b/first.stderr": "error 1", "b/second.rt": "error 2", "b/second.stderr": "error 2"})
        self.assertEqual(status, 0, summary)
        self.assertIn("errors_test: 2 of 2 passed (2 tests in them), rattle_test: 1 of 1 passed (2 tests in them)", summary)

    def test_each_crate_has_the_code_that_a_build_links(self):
        for level in ("", ", baseline = True", ", o3 = True"):
            for target in ([], ["--target", "arm64-macos"]):
                with self.subTest(level=level, target=target), mock.patch("builder.TARGET", target):
                    status, _, summary = self.run_checks({
                        "a/BUILD.bazel": UNIT.replace('":one"', '":one"' + level), "a/src/lib.rt": "ok      adds\n"})
                    self.assertEqual(status, 0, summary)

    def test_a_failed_function_is_named_and_fails_the_run(self):
        status, said, summary = self.run_checks({"a/BUILD.bazel": UNIT, "a/src/lib.rt": "ok      adds\nFAILED  subtracts: panicked\n"})
        self.assertEqual(status, 1)
        for text in (said, summary):
            self.assertRegex(text, r"(?m)^FAILED +//a:run.*: FAILED  subtracts: panicked$")

    def test_a_message_with_a_line_too_many_fails_the_run(self):
        status, _, summary = self.run_checks({
            "b/BUILD.bazel": ERRORS, "b/first.rt": "error 1\nerror 3\n", "b/first.stderr": "error 1\n",
            "b/second.rt": "error 2", "b/second.stderr": "error 2"})
        self.assertEqual(status, 1)
        self.assertRegex(summary, r"(?m)^FAILED //b:first_test: ")
        self.assertIn("\n+error 3\n", summary)
        self.assertNotIn("second_test", summary)

    def test_a_file_that_compiles_fails_its_errors_test(self):
        status, _, summary = self.run_checks({
            "b/BUILD.bazel": ERRORS, "b/first.rt": "fine", "b/first.stderr": "fine", "b/second.rt": "error 2", "b/second.stderr": "error 2"})
        self.assertEqual(status, 1)
        self.assertIn("FAILED //b:first_test: the compiler ended with 0, not 1", summary)

    def test_what_can_not_run_is_named_with_the_reason(self):
        foreign = UNIT.replace('name = "one"', 'name = "one", cc_deps = []')
        status, _, summary = self.run_checks({
            "a/BUILD.bazel": UNIT, "a/src/lib.rt": "ok      adds\n", "c/BUILD.bazel": foreign, "c/src/lib.rt": "ok      adds\n"})
        self.assertEqual(status, 0, summary)
        self.assertIn("skipped //c:run: one calls foreign code, which Bazel links", summary)

    def test_a_computed_source_that_is_not_there_fails_the_run(self):
        """As a test that is skipped, it would go unseen when the step that computes the source stops working."""
        status, _, summary = self.run_checks({"a/BUILD.bazel": UNIT, "c/BUILD.bazel": UNIT, "c/src/lib.rt": "ok      adds\n"})
        self.assertEqual(status, 1)
        self.assertRegex(summary, r"(?m)^FAILED //a:run: its source //a:src/lib.rt is not there")

    def test_no_test_at_all_is_a_failure(self):
        self.assertEqual(self.run_checks({}, "library/...")[0], 1)


if __name__ == "__main__":
    unittest.main()
