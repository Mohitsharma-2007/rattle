#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""real_compiler.py COMPILER OUT [MODULE...]: the tests of this folder that need the real compiler.

The tests of cargo-rattle mostly use a stand-in for the compiler. A few classes build and run real
programs, and are skipped unless $RATTLE_COMPILER names a compiler package. This makes such a package
in OUT (COMPILER as `rattle`, and `std/`: the standard library of this checkout, built with it and not
proved) and runs those classes of each MODULE. A test that is skipped here fails the run, and so does a
module that has none: the point is that they ran.

.github/workflows/rattle-programs.yml runs it with the compiler that bootstrap.yml built.
"""

import importlib
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
CLASSES = ("WithTheRealCompiler", "RealCompiler")
# Every test module here that has one of these classes.
MODULES = sorted(path.stem for path in HERE.glob("test_*.py")
                 if re.search(r"^class (%s)\(" % "|".join(CLASSES), path.read_text(encoding="utf-8"), re.MULTILINE))


def build_package(compiler, folder):
    """A compiler package in `folder`. stack/rattle-std.sh says what is in one."""
    subprocess.run(["bash", ROOT / "stack/rattle-std.sh", compiler, ROOT / "rattle", folder], check=True)


def load(names):
    """The tests of the classes in CLASSES of each module; a module without one is an error."""
    suite = unittest.TestSuite()
    for name in names:
        module = importlib.import_module(name)
        found = [getattr(module, c) for c in CLASSES if hasattr(module, c)]
        if not found:
            sys.exit("%s has no test that needs the real compiler" % name)
        for case in found:
            suite.addTests(unittest.defaultTestLoader.loadTestsFromTestCase(case))
    return suite


def ran_all(result):
    return result.wasSuccessful() and result.testsRun > 0 and not result.skipped


def main(argv):
    if len(argv) < 2:
        sys.exit("usage: real_compiler.py COMPILER OUT [MODULE...]")
    package = Path(argv[1]).resolve() / "package"
    build_package(Path(argv[0]).resolve(), package)
    os.environ["RATTLE_COMPILER"] = str(package)  # the modules read it when they are imported
    sys.path.insert(0, str(HERE))
    result = unittest.TextTestRunner(verbosity=2, stream=sys.stdout).run(load(argv[2:] or MODULES))
    for test, why in result.skipped:
        print("SKIPPED, which is a failure here: %s (%s)" % (test, why))
    print("real compiler: %d run, %d failed, %d skipped" % (
        result.testsRun, len(result.failures) + len(result.errors), len(result.skipped)))
    return 0 if ran_all(result) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
