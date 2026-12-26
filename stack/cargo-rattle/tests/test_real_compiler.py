# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests of real_compiler.py that need no compiler: what it counts as a run, and the package that it makes."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import real_compiler


class WhatCounts(unittest.TestCase):
    def result(self, *outcomes):
        class Case(unittest.TestCase):
            def test_it(self):
                for outcome in outcomes:
                    with self.subTest(outcome):
                        if outcome == "skip":
                            self.skipTest("no compiler")
                        self.assertEqual(outcome, "pass")
        return unittest.defaultTestLoader.loadTestsFromTestCase(Case).run(unittest.TestResult())

    def test_only_a_run_with_no_skip_and_no_failure_passes(self):
        self.assertTrue(real_compiler.ran_all(self.result("pass")))
        self.assertFalse(real_compiler.ran_all(self.result("skip")))
        self.assertFalse(real_compiler.ran_all(self.result("fail")))
        self.assertFalse(real_compiler.ran_all(unittest.TestResult()))

    def test_every_module_of_the_list_has_such_a_test(self):
        self.assertIn("test_libc_image", real_compiler.MODULES)
        for name in real_compiler.MODULES:
            self.assertGreater(real_compiler.load([name]).countTestCases(), 0, name)

    def test_a_module_without_one_is_refused(self):
        with self.assertRaises(SystemExit) as stopped:
            real_compiler.load(["test_tree"])
        self.assertIn("no test that needs the real compiler", str(stopped.exception))


class Package(unittest.TestCase):
    """A stand-in compiler that writes the outputs it is asked for, and refuses an input that is not there."""

    STAND_IN = r"""#!/bin/bash
set -eu
[ "$1 $5" != "$FAIL" ] || exit 3
while [ $# -gt 0 ]; do
  case $1 in
    --output | --codegen-output | --export-output) echo made > "$2"; shift ;;
    *.rti | *.rtc | *.rtb | *.rtg | *.rt) [ -f "$1" ] || { echo "no $1" >&2; exit 4; } ;;
  esac
  shift
done
"""

    def package(self, fail=""):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        compiler = Path(folder.name) / "compiler"
        compiler.write_text(self.STAND_IN, encoding="utf-8")
        compiler.chmod(0o755)
        made = Path(folder.name) / "package"
        with mock.patch.dict(os.environ, FAIL=fail):
            real_compiler.build_package(compiler, made)
        return made

    def test_it_has_the_compiler_and_every_file_of_each_library_crate(self):
        made = self.package()
        self.assertTrue((made / "rattle").is_file())
        crates = ("core", "os", "access", "heap", "global", "alloc", "std")
        self.assertEqual({p.name for p in (made / "std").iterdir()},
                         {c + "." + kind for c in crates for kind in ("rti", "rtc", "rtb", "rtg", "rts")})

    def test_a_step_that_fails_ends_the_run(self):
        with self.assertRaises(subprocess.CalledProcessError):
            self.package(fail="bodies heap")


if __name__ == "__main__":
    unittest.main()
