# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Doc tests, benchmarks and fuzz targets are built with the compiler that `build` takes, wherever that is found.

No program is built: the tests look at the compiler that each command would start.

Run: python3 -m unittest discover -s tests -p "test_one_compiler.py" -v
"""

import os
import unittest
from pathlib import Path
from unittest import mock

from test_build import Base, make_compiler, write
from test_cargo_rattle import _cwd, cargo_rattle

COMMANDS = (("test", "--doc"), ("bench", "--no-run"), ("fuzz", "run", "one", "--runs", "1"))


class Found(Exception):
    """Raised in place of a build, with the compiler that it would start."""


class OneCompiler(Base):
    def setUp(self):
        super().setUp()
        self.folder = self.project("hello")
        write(self.folder / "src/lib.rt", "/// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n")
        (self.folder / "src/main.rt").unlink()
        write(self.folder / "benches/one.rt", "fn main() {}\n")
        write(self.folder / "fuzz/fuzz_targets/one.rt", "fn main() {}\n")

        def app_command(compiler, *_):
            raise Found(compiler)
        patch = mock.patch.object(cargo_rattle, "app_command", app_command)
        patch.start()
        self.addCleanup(patch.stop)

    def each_starts(self, compiler, *options, folder=None):
        """Each command and `build` start the program of `compiler`."""
        exe = compiler / cargo_rattle.compiler_names()[0]
        for command in COMMANDS:
            with self.subTest(command=command[0]):
                with self.assertRaises(Found) as found:
                    self.run_in(folder or self.folder, *command, *options)
                self.assertEqual(found.exception.args[0].exe.resolve(), exe.resolve())
        with self.subTest(command="build"):
            code, out, err = self.run_in(folder or self.folder, "build", *options)
            self.assertEqual(code, 0, out + err)
            started = self.fake.calls[-1][0][0]
            self.assertTrue(os.path.isabs(started), started)  # the step runs in another folder than the user's
            self.assertEqual(Path(started).resolve(), exe.resolve())

    def each_refuses(self, *words):
        for command in COMMANDS + (("build",),):
            with self.subTest(command=command[0]):
                code, _, err = self.run_in(self.folder, *command)
                self.assertEqual(code, 1)
                for word in words:
                    self.assertIn(word, err)

    def test_the_rattle_on_the_path(self):
        with mock.patch.dict(os.environ, {"PATH": str(self.compiler)}):
            self.each_starts(self.compiler)

    def test_a_downloaded_package(self):
        self.each_starts(make_compiler(self.tmp / "home/Downloads" / cargo_rattle.compiler_names()[1]))

    def test_the_environment_before_the_path(self):
        other = make_compiler(self.tmp / "other")
        with mock.patch.dict(os.environ, {"PATH": str(self.compiler), "RATTLE_COMPILER": str(other)}):
            self.each_starts(other)

    def test_the_option_may_name_the_program_or_a_folder_from_here(self):
        exe = self.compiler / cargo_rattle.compiler_names()[0]
        self.each_starts(self.compiler, "--compiler", str(exe))
        with _cwd(self.folder / "src"):
            relative = os.path.relpath(self.compiler)
        self.each_starts(self.compiler, "--compiler", relative, folder=self.folder / "src")

    def test_a_package_beside_the_project_is_named_and_not_started(self):
        name = cargo_rattle.compiler_names()[1]
        make_compiler(self.work / name)
        self.each_refuses("is not started on its own", str(self.work / name))

    def test_none_is_a_refusal_that_says_where_to_get_one(self):
        self.each_refuses("no Rattle compiler found", cargo_rattle.RELEASES)


class OnWindows(Base):
    windows = True

    def test_they_are_refused_and_build_is_not(self):
        folder = self.project("hello")
        write(folder / "benches/one.rt", "fn main() {}\n")
        code, _, err = self.run_in(folder, "bench", "--compiler", str(self.compiler))
        self.assertEqual(code, 1)
        self.assertIn("not built on Windows yet", err)
        code, out, err = self.run_in(folder, "build", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, out + err)


if __name__ == "__main__":
    unittest.main()
