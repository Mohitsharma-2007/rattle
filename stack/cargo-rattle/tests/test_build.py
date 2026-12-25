# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `new`, `init`, `build`, `run`, `check` and `clean`: from a downloaded compiler package to a
running program, with no Bazel.

The compiler is replaced by a stand-in: `run_compiler` (the one place where this command starts it) answers
like `rattle` does, records each command line, and writes the files that the real step would write. So
nothing here needs the real compiler, and the tests run on any system. The tests that run the program that
a build made need a POSIX shell (the stand-in writes a script), and are skipped on Windows. The last layer
runs the real compiler on a real package, and runs only when $RATTLE_COMPILER names a compiler package (the
folder with `rattle` and `std/`, which rattle/bootstrap/release.sh makes).

Run: python3 -m unittest discover -s tests -v
"""

import contextlib
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from test_cargo_rattle import SCRIPT, _cwd, cargo_rattle, run_cargo_rattle

POSIX = os.name != "nt"
STD = ("core", "os", "access", "heap", "global", "alloc", "std")


def make_compiler(folder):
    """A folder that looks like a compiler package: `rattle` and `std/` with a file for each crate."""
    folder = Path(folder)
    (folder / "std").mkdir(parents=True)
    (folder / cargo_rattle.compiler_names()[0]).write_bytes(b"not a compiler")
    for lib in STD:
        for ext in (".rti", ".rtc", ".rtg", ".rto", ".rts"):
            (folder / "std" / (lib + ext)).write_bytes(b"x")
    return folder


class Fake:
    """The stand-in for `run_compiler`: records (command, cwd) and writes what each step writes."""

    def __init__(self, program_text="exit 0", status=0, say_out="", say_err=""):
        self.calls = []
        self.program_text = program_text
        self.status, self.say_out, self.say_err = status, say_out, say_err
        self.fail_on = None  # the step (`interface`, `bodies`, `object`, `build`) that fails

    def __call__(self, command, cwd):
        self.calls.append((list(command), Path(cwd)))
        step = command[1]
        if step == self.fail_on:
            return 1, "", "error: expected `u8`, found `&str`\n\nfound 1 error\n"
        outputs = [command[command.index(o) + 1] for o in ("--output", "--codegen-output",
                                                           "--export-output") if o in command]
        for out in outputs:
            path = Path(cwd) / out
            path.parent.mkdir(parents=True, exist_ok=True)
            if step == "build":
                path.write_text("#!/bin/sh\n%s\n" % self.program_text, encoding="utf-8")
                path.chmod(0o755)
            else:
                path.write_bytes(b"out")
        return self.status, self.say_out, self.say_err

    def steps(self):
        return [c[1] for c, _ in self.calls]

    def commands(self, step):
        return [c for c, _ in self.calls if c[1] == step]


class Names(Fake):
    """A stand-in that refuses what the compiler refuses: a crate whose root file names (`app_a::`) a crate
    of the project that its command line does not give it."""

    def __call__(self, command, cwd):
        step = command[1]
        if step == "build":
            given = [arg.partition("=")[2].split(",") for arg in command if "=" in arg and not arg.endswith(".rti")]
            crates = [(root, names) for root, *names in given]
        elif step in ("interface", "bodies"):
            crates = [(command[-1], [Path(arg).stem for arg in command if arg.endswith(".rti")])]
        else:
            crates = []
        for root, names in crates:
            for name in re.findall(r"\b(app_\w+)::", (Path(cwd) / root).read_text(encoding="utf-8")):
                if name not in names:
                    self.calls.append((list(command), Path(cwd)))
                    return 1, "", "error: cannot find crate `%s`\n" % name
        return super().__call__(command, cwd)


def write(path, text=""):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.encode("utf-8"))
    return path


class Base(unittest.TestCase):
    windows = False  # which compiler package the tests pretend to have: Linux's, whatever this system is

    def setUp(self):
        system = mock.patch.object(cargo_rattle, "IS_WINDOWS", self.windows)
        system.start()
        self.addCleanup(system.stop)
        self._tmp = tempfile.TemporaryDirectory(prefix="cargo-rattle-build-")
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name).resolve()
        self.compiler = make_compiler(self.tmp / "compiler")
        self.work = self.tmp / "work"
        self.work.mkdir()
        self.fake = Fake()
        patcher = mock.patch.object(cargo_rattle, "run_compiler", self.fake)
        patcher.start()
        self.addCleanup(patcher.stop)
        # no search outside the folders of the test: a real package in ~/Downloads must not be found
        home = mock.patch.object(Path, "home", return_value=self.tmp / "home")
        home.start()
        self.addCleanup(home.stop)
        env = mock.patch.dict(os.environ, {}, clear=False)
        env.start()
        self.addCleanup(env.stop)
        for name in ("RATTLE_COMPILER", "RATTLE_STD"):
            os.environ.pop(name, None)
        path = mock.patch.dict(os.environ, {"PATH": str(self.tmp / "empty")})
        path.start()
        self.addCleanup(path.stop)

    def run_in(self, folder, *argv):
        with _cwd(folder):
            return run_cargo_rattle(*argv)

    def project(self, name="hello", main=True, extra=None):
        """A project folder made by `new`; `extra` changes its manifest."""
        folder = self.work / name
        code, _, err = self.run_in(self.work, "new", name)
        self.assertEqual(code, 0, err)
        if extra:
            manifest = json.loads((folder / "Rattle.json").read_text(encoding="utf-8"))
            manifest.update(extra)
            (folder / "Rattle.json").write_text(json.dumps(manifest), encoding="utf-8")
        return folder

    def build(self, folder, *argv):
        return self.run_in(folder, "build", "--compiler", str(self.compiler), *argv)

    def two_crates(self, name="app"):
        """A program with two libraries below it, in crates/."""
        folder = self.project(name)
        write(folder / "crates/app_a/src/lib.rt", "pub fn a() {}\n")
        write(folder / "crates/app_b/src/lib.rt", "pub fn b() {}\n")
        manifest = {"name": name, "version": "0.1.0", "crates": {
            name: {"path": ".", "deps": ["std", "app_a", "app_b"]},
            "app_a": {"path": "crates/app_a", "deps": ["std"]},
            "app_b": {"path": "crates/app_b", "deps": ["std", "app_a"]}}}
        write(folder / "Rattle.json", json.dumps(manifest))
        return folder


class New(Base):
    def test_a_new_program_is_three_files_and_nothing_else(self):
        code, out, err = self.run_in(self.work, "new", "hello")
        self.assertEqual(code, 0, err)
        found = sorted(p.relative_to(self.work / "hello").as_posix()
                       for p in (self.work / "hello").rglob("*") if p.is_file())
        self.assertEqual(found, [".gitignore", "Rattle.json", "src/main.rt"])
        self.assertEqual((self.work / "hello/.gitignore").read_text(), "/target\n")

    def test_the_manifest_is_the_one_that_pack_reads(self):
        self.run_in(self.work, "new", "hello")
        manifest = json.loads((self.work / "hello/Rattle.json").read_text(encoding="utf-8"))
        self.assertEqual(manifest, {"name": "hello", "version": "0.1.0",
                                    "crates": {"hello": {"path": ".", "deps": ["std"]}}})
        archive, read, synthesised = cargo_rattle.pack_folder(self.work / "hello")
        self.assertEqual((read["name"], synthesised), ("hello", False))
        self.assertNotIn(".gitignore", __import__("zipfile").ZipFile(archive).namelist())
        archive.unlink()

    def test_the_program_has_a_function_with_a_contract_and_lf_line_ends(self):
        self.run_in(self.work, "new", "hello")
        data = (self.work / "hello/src/main.rt").read_bytes()
        text = data.decode("utf-8")
        self.assertIn("requires {", text)
        self.assertIn("ensures { result \u2261 x + x }", text)
        self.assertIn("fn main()", text)
        self.assertNotIn(b"\r", data)

    def test_a_library_has_lib_rt_and_no_main(self):
        code, _, err = self.run_in(self.work, "new", "tiny", "--lib")
        self.assertEqual(code, 0, err)
        self.assertTrue((self.work / "tiny/src/lib.rt").is_file())
        self.assertFalse((self.work / "tiny/src/main.rt").exists())
        self.assertIn("ensures", (self.work / "tiny/src/lib.rt").read_text(encoding="utf-8"))

    def test_an_existing_folder_is_refused_and_not_touched(self):
        (self.work / "hello").mkdir()
        write(self.work / "hello/keep.txt", "mine")
        code, _, err = self.run_in(self.work, "new", "hello")
        self.assertEqual(code, 1)
        self.assertIn("already exists", err)
        self.assertEqual(sorted(p.name for p in (self.work / "hello").iterdir()), ["keep.txt"])

    def test_a_bad_name_is_refused_with_a_name_to_try(self):
        for given, hint in (("Hello-World", "helloworld"), ("hello_world", "helloworld"),
                            ("2fast", None), ("std", None)):
            code, _, err = self.run_in(self.work, "new", given)
            self.assertEqual(code, 1, given)
            self.assertIn("`%s`" % given, err)
            if hint:
                self.assertIn("try `%s`" % hint, err)
            self.assertFalse((self.work / given).exists(), given)

    def test_a_folder_with_spaces_and_umlauts_needs_a_name_of_its_own(self):
        folder = "my project/gr\u00fc\u00dfe"
        code, _, err = self.run_in(self.work, "new", folder)
        self.assertEqual(code, 1)
        self.assertIn("--name", err)
        code, _, err = self.run_in(self.work, "new", folder, "--name", "greet")
        self.assertEqual(code, 0, err)
        manifest = json.loads((self.work / folder / "Rattle.json").read_text(encoding="utf-8"))
        self.assertEqual(manifest["name"], "greet")

    def test_init_writes_into_the_folder_and_names_the_package_after_it(self):
        folder = self.work / "fresh"
        folder.mkdir()
        code, _, err = self.run_in(folder, "init")
        self.assertEqual(code, 0, err)
        self.assertEqual(json.loads((folder / "Rattle.json").read_text())["name"], "fresh")
        self.assertTrue((folder / "src/main.rt").is_file())

    def test_init_keeps_a_main_that_is_there_and_adds_to_a_gitignore(self):
        folder = self.work / "old"
        write(folder / "src/main.rt", "fn main() {}\n")
        write(folder / ".gitignore", "*.log")
        code, _, err = self.run_in(folder, "init")
        self.assertEqual(code, 0, err)
        self.assertEqual((folder / "src/main.rt").read_text(), "fn main() {}\n")
        self.assertEqual((folder / ".gitignore").read_text(), "*.log\n/target\n")
        self.run_in(folder, "init", "--name", "other")  # refused: a package already
        self.assertEqual((folder / ".gitignore").read_text(), "*.log\n/target\n")

    def _init_kind(self, name, *files):
        folder = self.work / name
        for file in files:
            write(folder / "src" / file, "// mine\n")
        folder.mkdir(exist_ok=True)
        code, _, err = self.run_in(folder, "init", "--name", "found")
        return folder, code, err

    def test_init_without_a_flag_keeps_a_main_and_makes_a_program(self):
        folder, code, err = self._init_kind("auto_main", "main.rt")
        self.assertEqual(code, 0, err)
        self.assertEqual(sorted(p.name for p in (folder / "src").iterdir()), ["main.rt"])
        self.assertEqual(self.run_in(folder, "check", "--compiler", str(self.compiler))[0], 0)

    def test_init_without_a_flag_keeps_a_lib_and_makes_a_library(self):
        for file in ("lib.rt", "lib.rs"):
            folder, code, err = self._init_kind("auto_" + file.replace(".", "_"), file)
            self.assertEqual(code, 0, err)
            self.assertEqual(sorted(p.name for p in (folder / "src").iterdir()), [file])
            self.assertEqual((folder / "src" / file).read_text(), "// mine\n")

    def test_init_without_a_flag_and_without_sources_makes_a_program(self):
        folder, code, err = self._init_kind("auto_none")
        self.assertEqual(code, 0, err)
        self.assertEqual(sorted(p.name for p in (folder / "src").iterdir()), ["main.rt"])

    def test_init_without_a_flag_refuses_a_folder_with_both(self):
        folder, code, err = self._init_kind("auto_both", "main.rt", "lib.rt")
        self.assertEqual(code, 1)
        self.assertIn("cannot be a program", err)
        self.assertFalse((folder / "Rattle.json").exists())

    def test_init_with_a_flag_overrules_what_is_there(self):
        folder = self.work / "flag"
        write(folder / "src/lib.rt", "// mine\n")
        code, _, err = self.run_in(folder, "init", "--bin", "--name", "flag")
        self.assertEqual(code, 1)
        self.assertIn("cannot be a program", err)

    def test_init_of_a_path_that_is_not_a_folder_is_refused(self):
        write(self.work / "a_file", "x")
        code, _, err = self.run_in(self.work, "init", "a_file")
        self.assertEqual(code, 1)
        self.assertIn("is not a folder", err)

    def test_init_refuses_a_package_and_a_program_that_cannot_be_a_library(self):
        folder = self.project("p")
        code, _, err = self.run_in(folder, "init")
        self.assertEqual(code, 1)
        self.assertIn("package already", err)
        other = self.work / "q"
        write(other / "src/main.rt", "fn main() {}\n")
        code, _, err = self.run_in(other, "init", "--lib")
        self.assertEqual(code, 1)
        self.assertIn("cannot be a library", err)
        self.assertFalse((other / "Rattle.json").exists())


class FindingTheCompiler(Base):
    def project_here(self):
        return self.project("hello")

    def found(self, folder, *argv):
        with _cwd(folder):
            return cargo_rattle.locate_compiler(*argv)

    def test_the_option_names_a_folder_or_the_program(self):
        folder = self.project_here()
        self.assertEqual(self.found(folder, str(self.compiler)).exe, self.compiler / cargo_rattle.compiler_names()[0])
        exe = self.compiler / cargo_rattle.compiler_names()[0]
        self.assertEqual(self.found(folder, str(exe)).std, self.compiler / "std")

    def test_an_option_that_names_no_compiler_stops_and_does_not_search_on(self):
        folder = self.project_here()
        os.environ["RATTLE_COMPILER"] = str(self.compiler)
        code, _, err = self.run_in(folder, "build", "--compiler", str(self.tmp / "nothing"))
        self.assertEqual(code, 1)
        self.assertIn("--compiler names", err)
        self.assertEqual(self.fake.calls, [])

    def test_the_environment_comes_after_the_option_and_before_the_path(self):
        folder = self.project_here()
        os.environ["RATTLE_COMPILER"] = str(self.compiler)
        self.assertEqual(self.found(folder, None).std, self.compiler / "std")
        other = make_compiler(self.tmp / "other")
        self.assertEqual(self.found(folder, str(other)).std, other / "std")

    def test_a_rattle_on_the_path_finds_the_std_beside_the_package_it_is_linked_from(self):
        folder = self.project_here()
        with mock.patch.dict(os.environ, {"PATH": str(self.compiler)}):
            self.assertEqual(self.found(folder, None).std, self.compiler / "std")

    def test_an_unpacked_package_in_downloads_is_found_even_when_it_was_unpacked_twice(self):
        folder = self.project_here()
        name = cargo_rattle.compiler_names()[1]
        make_compiler(self.tmp / "home" / "Downloads" / name / name)
        self.assertEqual(self.found(folder, None).std, self.tmp / "home/Downloads" / name / name / "std")

    def test_a_package_in_the_current_folder_or_above_is_never_started_but_is_named(self):
        name = cargo_rattle.compiler_names()[1]
        make_compiler(self.work / name)  # above the project: someone's clone has a compiler in it
        folder = self.project_here()
        make_compiler(folder / "rattle-here")
        shutil.move(str(folder / "rattle-here"), str(folder / name))
        for where in (folder, folder / "src"):
            self.assertIsNone(self.found(where, None))
            code, _, err = self.run_in(where, "build")
            self.assertEqual(code, 1)
            self.assertIn("no Rattle compiler found", err)
            self.assertIn("--compiler", err)
            self.assertIn("is not started on its own", err)
        self.assertEqual(self.fake.calls, [])
        with _cwd(folder):
            self.assertEqual(cargo_rattle.compiler_nearby().exe.parent, folder / name)
        _, _, err = self.run_in(folder, "build")
        self.assertIn("--compiler %s" % cargo_rattle._quote_argument(str(folder / name)), err)

    def test_the_current_folder_is_not_on_the_path_whatever_the_system(self):
        folder = self.project_here()
        exe_name = cargo_rattle.compiler_names()[0]
        make_compiler(folder / "here")
        for item in (folder / "here" / exe_name, folder / "here" / "std"):
            shutil.move(str(item), str(folder / item.name))
        for path in ("", os.pathsep, ".", os.pathsep.join(["", "."]), "bin", os.curdir + os.sep):
            with mock.patch.dict(os.environ, {"PATH": path}):
                self.assertIsNone(cargo_rattle.which_on_path(exe_name), path)
                self.assertIsNone(self.found(folder, None), path)
        # an absolute entry is the user's own choice, and counts
        with mock.patch.dict(os.environ, {"PATH": str(folder)}):
            self.assertEqual(self.found(folder, None).exe, folder / exe_name)

    @unittest.skipUnless(os.name == "nt", "shutil.which looks in the current folder only on Windows")
    def test_the_standard_which_would_have_found_it_on_windows(self):
        """The control: Windows' own search finds a program in the current folder, past PATH."""
        folder = self.project_here()
        write(folder / "rattle.exe", "x")
        with _cwd(folder), mock.patch.dict(os.environ, {"PATH": os.environ.get("SystemRoot", "C:\\Windows")}):
            os.environ.pop("NoDefaultCurrentDirectoryInExePath", None)
            self.assertIsNotNone(shutil.which("rattle.exe"))
            self.assertIsNone(cargo_rattle.which_on_path("rattle.exe"))

    def test_with_none_the_refusal_says_where_to_get_one_in_one_sentence(self):
        folder = self.project_here()
        code, _, err = self.run_in(folder, "build")
        self.assertEqual(code, 1)
        self.assertEqual(err.count("\n"), 1)
        self.assertIn("no Rattle compiler found", err)
        self.assertIn(cargo_rattle.RELEASES, err)
        self.assertIn(cargo_rattle.compiler_names()[1], err)
        self.assertEqual(self.fake.calls, [])

    def test_the_std_that_the_environment_names_is_used(self):
        folder = self.project_here()
        shutil.move(str(self.compiler / "std"), str(self.tmp / "elsewhere"))
        os.environ["RATTLE_STD"] = str(self.tmp / "elsewhere")
        self.assertEqual(self.found(folder, str(self.compiler)).std, self.tmp / "elsewhere")


class Build(Base):
    def test_a_program_is_one_build_command_with_the_package_std_and_relative_paths(self):
        folder = self.project()
        code, out, err = self.build(folder)
        self.assertEqual(code, 0, err)
        (command, cwd), = self.fake.calls
        self.assertEqual(cwd, folder)
        self.assertEqual(command[:2], [str(self.compiler / cargo_rattle.compiler_names()[0]), "build"])
        self.assertIn("--unproved", command)
        self.assertEqual(command[command.index("--crate-name") + 1], "hello")
        self.assertEqual(command[command.index("--library-crates") + 1], ",".join(STD))
        for lib in STD:
            self.assertIn("%s=%s" % (lib, self.compiler / "std" / (lib + ".rti")), command)
        self.assertEqual(command[-1], "hello=src/main.rt,core,std")
        self.assertNotIn("-O3", command)
        self.assertNotIn("--baseline", command)
        self.assertTrue((folder / "target/debug/hello").is_file())

    def test_the_output_is_moved_into_place_and_nothing_else_is_left_in_it(self):
        folder = self.project()
        self.build(folder)
        names = sorted(p.name for p in (folder / "target/debug").iterdir())
        self.assertEqual(names, [".fingerprint", "hello"])
        self.assertEqual(sorted(p.name for p in (folder / "target").iterdir()), ["debug"])

    def test_two_crates_below_a_program_come_first_and_each_sees_what_it_needs(self):
        folder = self.two_crates()
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        command, = self.fake.commands("build")
        crates = [a for a in command if "=" in a and not a.endswith(".rti")
                  and not a.startswith("--")]
        self.assertEqual(crates, ["app_a=crates/app_a/src/lib.rt,core,alloc,std",
                                  "app_b=crates/app_b/src/lib.rt,core,alloc,std,app_a",
                                  "app=src/main.rt,core,std,app_a,app_b"])

    def test_a_circle_a_missing_crate_and_a_program_as_a_dependency_are_refused(self):
        folder = self.two_crates()
        manifest = json.loads((folder / "Rattle.json").read_text())
        for change, words in (
                (lambda m: m["crates"]["app_a"].update(deps=["app_b"]), "in a circle"),
                (lambda m: m["crates"]["app_a"].update(deps=["nope"]), "neither a crate of this project"),
                (lambda m: m["crates"]["app_a"].update(deps=["app"]), "which is a program")):
            bad = json.loads(json.dumps(manifest))
            change(bad)
            write(folder / "Rattle.json", json.dumps(bad))
            code, _, err = self.build(folder)
            self.assertEqual(code, 1, words)
            self.assertIn(words, err)
        self.assertEqual(self.fake.calls, [])

    def test_a_crate_with_both_a_main_and_a_lib_or_neither_is_refused(self):
        folder = self.project()
        write(folder / "src/lib.rt", "pub fn f() {}\n")
        code, _, err = self.build(folder)
        self.assertEqual(code, 1)
        self.assertIn("both src/main and src/lib", err)
        (folder / "src/lib.rt").unlink()
        (folder / "src/main.rt").unlink()
        code, _, err = self.build(folder)
        self.assertEqual(code, 1)
        self.assertIn("no src/main.rt and no src/lib.rt", err)

    def test_release_asks_for_every_pass_and_goes_to_its_own_folder(self):
        folder = self.project()
        code, _, err = self.build(folder, "--release")
        self.assertEqual(code, 0, err)
        self.assertIn("-O3", self.fake.commands("build")[0])
        self.assertTrue((folder / "target/release").is_dir())
        self.assertFalse((folder / "target/debug").exists())
        self.assertIn("`release` profile [optimized]", err)

    def test_the_status_lines_are_cargos_and_the_note_comes_once_after_them(self):
        folder = self.project()
        _, out, err = self.build(folder)
        lines = err.splitlines()
        self.assertRegex(lines[0], r"^   Compiling hello v0\.1\.0 \(.+\)$")
        self.assertRegex(lines[1], r"^    Finished `dev` profile target\(s\) in \d+\.\d\ds$")
        self.assertEqual(lines[2], cargo_rattle.NOT_PROVED)
        self.assertEqual(len(lines), 3)
        self.assertEqual(out, "")

    def test_the_compilers_own_note_is_not_said_twice_and_its_other_lines_stay(self):
        self.fake.say_err = ("note: this build checks no proof, so no theorem covers it\n"
                             "warning: unused variable `x`\n")
        folder = self.project()
        _, _, err = self.build(folder)
        self.assertNotIn("checks no proof", err)
        self.assertIn("warning: unused variable `x`", err)
        self.assertEqual(err.count("nothing was proved"), 1)

    def test_quiet_says_no_status_but_still_says_nothing_was_proved(self):
        folder = self.project()
        _, _, err = self.build(folder, "-q")
        self.assertEqual(err.strip(), cargo_rattle.NOT_PROVED)

    def test_a_second_build_of_the_same_sources_runs_no_compiler(self):
        folder = self.project()
        self.build(folder)
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.fake.calls), 1)
        self.assertNotIn("Compiling", err)
        self.assertIn("Finished", err)
        self.assertIn(cargo_rattle.NOT_PROVED, err)

    def test_an_edited_source_a_dependency_or_another_compiler_builds_again(self):
        folder = self.two_crates()
        built = lambda: len(self.fake.commands("build"))
        self.build(folder, "--bin", "app")
        write(folder / "crates/app_a/src/lib.rt", "pub fn a() { }\n")  # a crate below
        self.build(folder, "--bin", "app")
        self.assertEqual(built(), 2)
        (self.compiler / "std/std.rti").write_bytes(b"a longer std")  # another library
        self.build(folder, "--bin", "app")
        self.assertEqual(built(), 3)
        self.build(folder, "--bin", "app", "--release")  # another profile
        self.assertEqual(built(), 4)
        self.build(folder, "--bin", "app")
        self.assertEqual(built(), 4)

    def change(self, folder, change):
        """Change the crates of a project's manifest."""
        manifest = json.loads((folder / "Rattle.json").read_text(encoding="utf-8"))
        change(manifest["crates"])
        write(folder / "Rattle.json", json.dumps(manifest))

    def ran(self, folder, *argv):
        """(exit status, the steps that ran) of one command."""
        self.fake.calls.clear()
        code, _, _ = self.run_in(folder, argv[0], "--compiler", str(self.compiler), *argv[1:])
        return code, self.fake.steps()

    def test_a_dependency_that_goes_is_refused_as_in_a_clean_folder(self):
        self.fake = Names()
        with mock.patch.object(cargo_rattle, "run_compiler", self.fake):
            for number, (argv, user) in enumerate((
                    (("build",), None), (("build", "--release"), None), (("check",), None),
                    (("build", "--bin", "app3"), "app_b"), (("build", "--lib"), "app_b"), (("check",), "app_b"))):
                with self.subTest(argv=argv, user=user):
                    folder = self.two_crates("app%d" % number)
                    file = "crates/app_b/src/lib.rt" if user else "src/main.rt"
                    write(folder / file, "fn f() { app_a::a() }\n")
                    self.assertEqual(self.ran(folder, *argv)[0], 0)
                    self.assertEqual(self.ran(folder, *argv), (0, []))  # nothing has changed
                    deps = lambda crates: crates[user or folder.name]["deps"]
                    self.change(folder, lambda crates: deps(crates).remove("app_a"))
                    clean = self.ran(folder, *argv, "--target-dir", str(self.tmp / ("clean%d" % number)))
                    self.assertEqual(clean[0], 101)
                    self.assertEqual(self.ran(folder, *argv)[0], 101)
                    self.assertEqual(self.ran(folder, *argv)[0], 101)  # and it is not taken for built
                    self.change(folder, lambda crates: deps(crates).append("app_a"))
                    self.assertEqual(self.ran(folder, *argv)[0], 0)

    def test_what_else_the_compiler_is_told_makes_a_new_build(self):
        folder = self.two_crates()
        write(folder / "crates/moved/src/lib.rt", "pub fn a() {}\n")
        build, steps = ("build", "--bin", "app"), ["interface", "bodies", "object"]
        self.ran(folder, *build)
        self.ran(folder, "build", "--lib")
        for change, programs, libraries in (
                # a library of the standard library that the program may name now
                (lambda crates: crates["app"]["deps"].append("os"), ["build"], []),
                (lambda crates: crates["app"]["deps"].reverse(), ["build"], []),
                # the same source in another folder: the program has its path in the text of a panic
                (lambda crates: crates["app_a"].update(path="crates/moved"), ["build"], steps * 2)):
            self.change(folder, change)
            self.assertEqual(self.ran(folder, *build), (0, programs))
            self.assertEqual(self.ran(folder, "build", "--lib"), (0, libraries))
            self.assertEqual(self.ran(folder, *build), (0, []))
            self.assertEqual(self.ran(folder, "build", "--lib"), (0, []))
        # a library that this compiler package has now is on every command line
        for ext in (".rti", ".rtc", ".rtg"):
            (self.compiler / "std" / ("simd" + ext)).write_bytes(b"x")
        with mock.patch.object(cargo_rattle, "_DOC_LIBRARIES", (*cargo_rattle._DOC_LIBRARIES, "simd")):
            self.assertEqual(self.ran(folder, *build), (0, ["build"]))
            self.assertEqual(self.ran(folder, "build", "--lib"), (0, steps * 2))

    def test_what_changes_no_output_builds_nothing_again(self):
        folder = self.two_crates()
        for argv in (("build",), ("build", "--release"), ("check",)):
            self.assertEqual(self.ran(folder, *argv)[0], 0)
        self.change(folder, lambda crates: crates["app"]["deps"].remove("std"))  # a program always has it
        for argv in (("build",), ("build", "--release"), ("check",), ("build", "-j", "3")):
            self.assertEqual(self.ran(folder, *argv), (0, []))
        moved = folder.rename(self.work / "moved")
        for argv in (("build",), ("build", "--release"), ("check",)):
            self.assertEqual(self.ran(moved, *argv), (0, []))

    def test_a_file_saved_while_a_command_runs_counts_for_the_crates_above_too(self):
        both = ["interface", "bodies"]
        for number, (argv, steps) in enumerate(((("check",), both * 3), (("build", "--lib"), [*both, "object"] * 2))):
            with self.subTest(argv=argv):
                folder, saved = self.two_crates("app%d" % number), []

                def compile_and_save(command, cwd):
                    done = self.fake(command, cwd)
                    if command[1] == "bodies" and not saved:  # app_a's: app_b, above it, comes next
                        saved.append(write(folder / "crates/app_a/src/lib.rt", "pub fn a(x: u64) {}\n"))
                    return done
                with mock.patch.object(cargo_rattle, "run_compiler", compile_and_save):
                    self.assertEqual(self.ran(folder, *argv), (0, steps))
                self.assertEqual(self.ran(folder, *argv), (0, steps))  # app_b was built against the old app_a
                self.assertEqual(self.ran(folder, *argv), (0, []))

    def test_a_file_saved_while_a_command_runs_and_put_back_counts_as_well(self):
        both = ["interface", "bodies"]
        for number, (argv, steps) in enumerate(((("build",), ["build"] * 2 + [*both, "object"] * 2),
                                                (("check",), both * 4))):
            with self.subTest(argv=argv):
                folder, saved = self.two_crates("app%d" % number), []
                write(folder / "crates/two/src/main.rt", "fn main() {}\n")  # a second program above app_a
                self.change(folder, lambda crates: crates.update(two={"path": "crates/two", "deps": ["std", "app_a"]}))
                library, old = folder / "crates/app_a/src/lib.rt", "pub fn a(x: u8) {}\n"

                def compile_and_save(command, cwd):
                    done = self.fake(command, cwd)
                    if not saved:
                        saved.append(write(library, "pub fn a(x: u64) {}\n"))
                    return done
                self.assertEqual(self.ran(folder, *argv), (0, steps))
                write(library, old)
                with mock.patch.object(cargo_rattle, "run_compiler", compile_and_save):
                    self.assertEqual(self.ran(folder, *argv), (0, steps))
                write(library, old)
                self.assertEqual(self.ran(folder, *argv), (0, steps))  # `two` was built from the other text
                self.assertEqual(self.ran(folder, *argv), (0, []))

    def built(self, folder, *argv):
        """The crates that one command compiled, in order."""
        self.assertEqual(self.ran(folder, *argv)[0], 0)
        return list(dict.fromkeys(command[command.index("--crate-name") + 1] for command, _ in self.fake.calls))

    def test_a_file_that_is_put_back_during_a_later_step_counts_as_well(self):
        for number, (argv, saved_in, put_back_in, again) in enumerate((
                (("check",), "app_a", "app_b", ["app_a", "app_b", "app0", "two"]),
                (("check",), "three", "two", ["two"]),  # `three` doesn't use app_a
                (("build",), "three", "two", ["two", "app_a", "app_b"]))):
            with self.subTest(argv=argv):
                folder, seen = self.two_crates("app%d" % number), []
                for program in ("three", "two"):
                    write(folder / "crates" / program / "src/main.rt", "fn main() {}\n")
                self.change(folder, lambda crates: crates.update(
                    three={"path": "crates/three", "deps": ["std"]},
                    two={"path": "crates/two", "deps": ["std", "app_a"]}))
                library = folder / "crates/app_a/src/lib.rt"
                texts = {saved_in: "pub fn a(x: u64) {}\n", put_back_in: library.read_text(encoding="utf-8")}

                def save_and_put_back(command, cwd):
                    crate = command[command.index("--crate-name") + 1]
                    if crate in texts and crate not in seen:
                        write(library, texts[crate])
                    seen.append(crate)
                    return self.fake(command, cwd)
                with mock.patch.object(cargo_rattle, "run_compiler", save_and_put_back):
                    self.built(folder, *argv)
                self.assertEqual(library.read_text(encoding="utf-8"), texts[put_back_in])
                self.assertEqual(self.built(folder, *argv), again)
                self.assertEqual(self.built(folder, *argv), [])

    def test_an_output_that_changes_while_a_command_runs_is_made_again(self):
        folder, changed = self.two_crates(), []
        write(folder / "crates/app_c/src/lib.rt", "pub fn c() {}\n")
        self.change(folder, lambda crates: crates.update(app_c={"path": "crates/app_c", "deps": ["std", "app_a"]}))

        def compile_and_change(command, cwd):
            if command[command.index("--crate-name") + 1] == "app_b" and not changed:
                changed.append(folder / "target/debug/app_a.rti")
                changed[0].write_bytes(b"from another command")
            return self.fake(command, cwd)
        with mock.patch.object(cargo_rattle, "run_compiler", compile_and_change):
            self.assertEqual(self.ran(folder, "build", "--lib"), (0, ["interface", "bodies", "object"] * 4))
        self.assertNotEqual(changed[0].read_bytes(), b"from another command")

    def test_a_command_reads_each_source_once(self):
        folder = self.two_crates()
        for argv in (("build",), ("build", "--lib"), ("check",)):
            self.ran(folder, *argv)
            with mock.patch.object(cargo_rattle, "sha256_file", side_effect=cargo_rattle.sha256_file) as read:
                self.assertEqual(self.ran(folder, *argv), (0, []))
            sources = [call.args[0].relative_to(folder).as_posix() for call in read.call_args_list
                       if call.args[0].suffix == ".rt"]
            self.assertEqual(len(sources), len(set(sources)), (argv, sources))

    def test_a_missing_output_builds_again(self):
        folder = self.project()
        self.build(folder)
        for p in (folder / "target/debug").glob("hello*"):
            p.unlink()
        self.build(folder)
        self.assertEqual(len(self.fake.calls), 2)

    def test_a_failed_build_exits_101_keeps_the_old_program_and_remembers_nothing(self):
        folder = self.project()
        self.build(folder)
        before = (folder / "target/debug/hello").read_bytes() if POSIX else b""
        write(folder / "src/main.rt", "fn main() { oops }\n")
        self.fake.fail_on = "build"
        code, out, err = self.build(folder)
        self.assertEqual(code, 101)
        self.assertIn("expected `u8`, found `&str`", err)
        self.assertIn("error: could not compile `hello`", err)
        self.assertNotIn("Finished", err)
        self.assertNotIn(cargo_rattle.NOT_PROVED, err)
        if POSIX:
            self.assertEqual((folder / "target/debug/hello").read_bytes(), before)
        self.assertEqual([p.name for p in (folder / "target/debug").glob(".*.part*")], [])
        self.fake.fail_on = None
        self.build(folder)  # the same bad sources are not "fresh"
        self.assertEqual(len(self.fake.calls), 3)

    def test_ctrl_c_stops_with_130_and_leaves_no_half_program(self):
        folder = self.project()

        def interrupted(command, cwd):
            (Path(cwd) / "target/debug").mkdir(parents=True, exist_ok=True)
            (Path(cwd) / "target/debug/.hello.part").write_bytes(b"half")
            raise KeyboardInterrupt
        with mock.patch.object(cargo_rattle, "run_compiler", interrupted):
            code, _, err = self.build(folder)
        self.assertEqual(code, 130)
        self.assertEqual([p.name for p in (folder / "target/debug").iterdir()], [])

    def test_a_path_with_spaces_and_non_ascii_letters_reaches_the_compiler_as_one_argument(self):
        folder = self.work / "a b" / "gr\u00fc\u00dfe \u65e5\u672c"
        self.run_in(self.work, "new", str(folder.relative_to(self.work)), "--name", "greet")
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        command, cwd = self.fake.calls[0]
        self.assertEqual(cwd, folder)
        self.assertIn("greet=src/main.rt,core,std", command)
        self.assertIn("--output", command)
        self.assertTrue(all(isinstance(a, str) for a in command))

    def test_a_comma_in_a_path_is_refused_as_the_compiler_would_split_it(self):
        folder = self.project()
        shutil.move(str(folder / "src"), str(folder / "a,b"))
        write(folder / "Rattle.json", json.dumps({"name": "hello", "version": "0.1.0", "crates": {
            "hello": {"path": "a,b", "deps": ["std"]}}}))
        write(folder / "a,b/src/main.rt", "fn main() {}\n")
        code, _, err = self.build(folder)
        self.assertEqual(code, 1)
        self.assertIn("comma", err)

    def test_a_target_dir_is_used_and_may_be_on_another_drive(self):
        folder = self.project()
        elsewhere = self.tmp / "elsewhere"
        code, _, err = self.build(folder, "--target-dir", str(elsewhere))
        self.assertEqual(code, 0, err)
        command, = self.fake.commands("build")
        self.assertEqual(Path(command[command.index("--output") + 1]), elsewhere / "debug/.hello.part")
        self.assertTrue((elsewhere / "debug/hello").exists() or not POSIX)
        self.assertFalse((folder / "target").exists())

    def test_the_compiler_folder_is_not_written_to(self):
        folder = self.project()
        before = sorted(str(p) for p in self.compiler.rglob("*"))
        for p in self.compiler.rglob("*"):
            if p.is_file():
                p.chmod(0o444)
        self.build(folder)
        self.run_in(folder, "check", "--compiler", str(self.compiler))
        self.assertEqual(sorted(str(p) for p in self.compiler.rglob("*")), before)

    def test_jobs_become_the_compilers_threads(self):
        folder = self.project()
        self.build(folder, "-j", "4")
        command = self.fake.commands("build")[0]
        self.assertEqual(command[command.index("--threads") + 1], "4")

    def test_verbose_shows_the_command(self):
        folder = self.project()
        _, _, err = self.build(folder, "-v")
        self.assertIn("Running `%s build --unproved" % (self.compiler / cargo_rattle.compiler_names()[0]), err)

    def test_the_project_is_found_from_a_folder_below_and_by_manifest_path(self):
        folder = self.project()
        (folder / "src/deeper").mkdir()
        code, _, err = self.run_in(folder / "src/deeper", "build", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.calls[0][1], folder)
        code, _, err = self.run_in(self.tmp, "build", "--compiler", str(self.compiler),
                                   "--manifest-path", str(folder / "Rattle.json"), "--target-dir",
                                   str(self.tmp / "t"))
        self.assertEqual(code, 0, err)

    def test_no_manifest_a_workspace_and_a_list_of_packages_are_each_refused(self):
        code, _, err = self.run_in(self.tmp, "build", "--compiler", str(self.compiler))
        self.assertEqual(code, 1)
        self.assertIn("could not find `Rattle.json`", err)
        for text, words in (('{"workspace": {"members": []}}', "has no member"),
                            ('{"packages": {}}', "no `crates`"),
                            ('{"name": "Bad", "version": "1", "crates": {"x": {}}}', "needs a `name`")):
            write(self.work / "m/Rattle.json", text)
            code, _, err = self.run_in(self.work / "m", "build", "--compiler", str(self.compiler))
            self.assertEqual(code, 1, text)
            self.assertIn(words, err)

    def test_a_bin_that_does_not_exist_and_a_library_that_does_not_exist_are_refused(self):
        folder = self.project()
        code, _, err = self.build(folder, "--bin", "nope")
        self.assertEqual((code, "the programs are: hello" in err), (1, True))
        code, _, err = self.build(folder, "--lib")
        self.assertEqual(code, 1)
        self.assertIn("no library", err)

    def test_a_library_is_built_by_the_steps_of_the_compiler_in_order(self):
        folder = self.project("tiny")
        (folder / "src/main.rt").unlink()
        write(folder / "src/lib.rt", "pub fn f() {}\n")
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.steps(), ["interface", "bodies", "object"])
        self.assertTrue((folder / "target/debug/tiny.rti").is_file())
        self.assertTrue((folder / "target/debug/tiny.rto").is_file())
        self.build(folder)
        self.assertEqual(len(self.fake.calls), 3)  # and fresh the second time

    def test_a_library_below_another_is_given_as_its_interface_and_its_export(self):
        folder = self.two_crates()
        self.build(folder, "--lib")
        calls = self.fake.calls
        self.assertEqual([c[1] for c, _ in calls], ["interface", "bodies", "object"] * 2)
        interface_b = calls[3][0]
        self.assertIn("target/debug/app_a.rti", interface_b)
        self.assertIn("target/debug/app_a.rtc", interface_b)
        object_b = calls[5][0]
        self.assertIn("target/debug/app_a.rtg", object_b)
        self.assertIn(str(self.compiler / "std/std.rtg"), object_b)

    def test_check_runs_interface_and_bodies_and_makes_no_program(self):
        folder = self.two_crates()
        code, _, err = self.run_in(folder, "check", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)
        self.assertEqual(set(self.fake.steps()), {"interface", "bodies"})
        self.assertEqual(self.fake.steps()[-2:], ["interface", "bodies"])
        self.assertTrue((folder / "target/check").is_dir())
        self.assertFalse((folder / "target/debug").exists())
        self.assertIn("checked its types, not its contracts", err)
        self.assertIn("Checking app v0.1.0", err)
        self.assertNotIn("Compiling", err)
        self.run_in(folder, "check", "--compiler", str(self.compiler))
        self.assertEqual(len(self.fake.calls), 6)  # three crates, two steps; fresh the second time

    def named(self, command):
        """The crates of the standard library whose interfaces one command names."""
        given = [Path(command[at + 1]) for at, word in enumerate(command) if word == "--interface"]
        layouts = [Path(command[at + 1]) for at, word in enumerate(command) if word == "--codegen-interface"]
        self.assertEqual([file.with_suffix(".rtc") for file in given], layouts)
        return [file.stem for file in given if file.parent == self.compiler / "std"]

    def test_check_names_the_same_library_crates_as_build(self):
        folder = self.two_crates()
        for app, below in ((["std"], ["std"]), (["std", "os"], ["std"]), (["std"], ["std", "os", "heap"]),
                           (["std", "alloc", "access"], ["global"]), ([], [])):
            with self.subTest(app=app, below=below):
                self.change(folder, lambda crates: (crates["app"].update(deps=app + ["app_a"]),
                                                    crates["app_a"].update(deps=below)))
                self.fake.calls.clear()
                for command in ("build", "check"):
                    code, _, err = self.run_in(folder, command, "--compiler", str(self.compiler))
                    self.assertEqual(code, 0, err)
                build, = self.fake.commands("build")
                listed = dict(word.split("=", 1) for word in build if word.startswith(("app=", "app_a=")))
                for step in ("interface", "bodies"):
                    for command in self.fake.commands(step):
                        name = command[command.index("--crate-name") + 1]
                        if name in listed:
                            self.assertEqual(self.named(command), [
                                crate for crate in listed[name].split(",")[1:] if crate in STD], (name, step))
                self.assertEqual(listed["app"].split(",")[1:3], ["core", "std"])
                self.assertTrue(set(app) - {"app_a"} <= set(listed["app"].split(",")))

    def test_a_failed_check_exits_101(self):
        folder = self.project()
        self.fake.fail_on = "bodies"
        code, _, err = self.run_in(folder, "check", "--compiler", str(self.compiler))
        self.assertEqual(code, 101)
        self.assertIn("could not compile `hello`", err)

    def test_a_package_by_path_is_built_before_the_program_and_announced(self):
        folder = self.project("hello", extra={"packages": {"extra": {"version": "1.2.3", "path": "../extra"}}})
        manifest = json.loads((folder / "Rattle.json").read_text())
        manifest["crates"]["hello"]["deps"] = ["std", "extra"]
        write(folder / "Rattle.json", json.dumps(manifest))
        write(self.work / "extra/Rattle.json", json.dumps({"name": "extra", "version": "1.2.3", "crates": {
            "extra": {"path": ".", "deps": ["std"]}}}))
        write(self.work / "extra/src/lib.rt", "pub fn e() {}\n")
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        command, = self.fake.commands("build")
        self.assertEqual([a for a in command if a.startswith(("extra=", "hello="))],
                         ["extra=" + str(self.work / "extra/src/lib.rt") + ",core,alloc,std",
                          "hello=src/main.rt,core,std,extra"])
        self.assertIn("Compiling extra v1.2.3", err)
        self.assertLess(err.index("Compiling extra"), err.index("Compiling hello"))

    def test_a_package_by_url_is_checked_unpacked_into_target_and_needs_no_network(self):
        source = self.work / "extra"
        write(source / "Rattle.json", json.dumps({"name": "extra", "version": "1.2.3", "crates": {
            "extra": {"path": ".", "deps": ["std"]}}}))
        write(source / "src/lib.rt", "pub fn e() {}\n")
        with _cwd(self.tmp):
            archive, _, _ = cargo_rattle.pack_folder(source)
        archive = self.tmp / archive
        digest = cargo_rattle.sha256_file(archive)
        url = "file:///" + archive.resolve().as_posix().lstrip("/")
        folder = self.project("hello", extra={"packages": {"extra": {
            "version": "1.2.3", "url": url, "sha256": digest}}})
        manifest = json.loads((folder / "Rattle.json").read_text())
        manifest["crates"]["hello"]["deps"] = ["std", "extra"]
        write(folder / "Rattle.json", json.dumps(manifest))
        with mock.patch.object(cargo_rattle.urllib.request, "urlopen", side_effect=AssertionError("network")):
            code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertIn("Downloading extra v1.2.3", err)
        self.assertTrue((folder / "target/packages/extra-1.2.3/src/lib.rt").is_file())
        command, = self.fake.commands("build")
        self.assertIn("extra=target/packages/extra-1.2.3/src/lib.rt,core,alloc,std", command)
        # a wrong hash is refused, with the unpacked folder still there and without it, and nothing is built
        manifest["packages"]["extra"]["sha256"] = "0" * 64
        write(folder / "Rattle.json", json.dumps(manifest))
        calls = len(self.fake.calls)
        for _ in range(2):
            code, _, err = self.build(folder)
            self.assertEqual(code, 1)
            self.assertIn("sha256", err)
            self.assertEqual(len(self.fake.calls), calls)
            shutil.rmtree(folder / "target", ignore_errors=True)

    def packed(self, version, text):
        """An entry of `packages` for a package `extra` whose library has `text`, by its url."""
        source = self.work / ("extra-" + version)
        write(source / "Rattle.json", json.dumps({"name": "extra", "version": version, "crates": {
            "extra": {"path": ".", "deps": ["std"]}}}))
        write(source / "src/lib.rt", text)
        with _cwd(self.tmp):
            archive, _, _ = cargo_rattle.pack_folder(source)
        archive = (self.tmp / archive).resolve()
        return {"version": version, "url": "file:///" + archive.as_posix().lstrip("/"),
                "sha256": cargo_rattle.sha256_file(archive)}

    def with_package(self, entry, name="extra"):
        folder = self.project("hello", extra={"packages": {name: entry}})
        manifest = json.loads((folder / "Rattle.json").read_text())
        manifest["crates"]["hello"]["deps"] = ["std", "extra"]
        write(folder / "Rattle.json", json.dumps(manifest))
        return folder

    def test_archives_holds_the_archive_of_an_https_package_and_offline_then_asks_no_server(self):
        entry = self.packed("1.2.3", "pub fn good() {}\n")
        entry["url"] = "https://example.com/extra-1.2.3.zip"
        folder = self.with_package(entry)
        shelf = self.work / "shelf"
        with mock.patch.object(cargo_rattle.urllib.request, "urlopen", side_effect=AssertionError("network")):
            code, _, err = self.build(folder, "--offline")
            self.assertEqual(code, 1)
            self.assertIn("its archive is not here", err)
            # other bytes under the archive's name are refused, and nothing is built
            write(shelf / "extra-1.2.3.zip", "not the archive")
            code, _, err = self.build(folder, "--offline", "--archives", str(shelf))
            self.assertEqual(code, 1)
            self.assertIn("sha256", err)
            self.assertEqual(self.fake.calls, [])
            shutil.copy(self.tmp / "extra-1.2.3.zip", shelf / "extra-1.2.3.zip")
            code, _, err = self.build(folder, "--offline", "--archives", str(shelf))
            self.assertEqual(code, 0, err)
            self.assertEqual((folder / "target/packages/extra-1.2.3/src/lib.rt").read_text(), "pub fn good() {}\n")
            command, = self.fake.commands("build")
            self.assertIn("extra=target/packages/extra-1.2.3/src/lib.rt,core,alloc,std", command)
            self.assertIn("Unpacking extra v1.2.3", err)
            self.assertNotIn("Downloading", err)
            # `test` has no such option: it uses what that build left in `target`, and asks no server
            write(folder / "tests/api.rt", "fn main() {}\n")
            code, out, err = self.run_in(folder, "test", "--no-run", "--compiler", str(self.compiler))
            self.assertEqual(code, 0, out + err)

    def test_check_run_and_coverage_take_archives_too_and_a_path_from_the_folder_you_are_in(self):
        entry = self.packed("1.2.3", "pub fn good() {}\n")
        entry["url"] = "https://example.com/extra-1.2.3.zip"
        folder = self.with_package(entry)
        with mock.patch.object(cargo_rattle.urllib.request, "urlopen", side_effect=AssertionError("network")):
            # the stand-in's program is a shell script, which Windows cannot start
            for command in ("check",) + (("run", "coverage") if os.name != "nt" else ()):
                shutil.rmtree(folder / "target", ignore_errors=True)
                code, out, err = self.run_in(folder, command, "--compiler", str(self.compiler), "--offline",
                                             "--archives", os.path.relpath(self.tmp, folder))
                self.assertEqual(code, 0, out + err)
                self.assertTrue((folder / "target/packages/extra-1.2.3/src/lib.rt").is_file())

    def test_an_archive_from_archives_has_to_pass_the_checks_of_a_downloaded_one(self):
        entry = self.packed("1.2.3", "pub fn good() {}\n")
        entry["url"] = "https://example.com/extra-1.2.3.zip"
        shelf = self.work / "shelf"
        # its sha256 is the entry's, and inside is another version
        other = self.packed("1.2.4", "pub fn other() {}\n")
        shelf.mkdir()
        shutil.copy(self.tmp / "extra-1.2.4.zip", shelf / "extra-1.2.3.zip")
        folder = self.with_package({**entry, "sha256": other["sha256"]})
        code, _, err = self.build(folder, "--offline", "--archives", str(shelf))
        self.assertEqual(code, 1)
        self.assertIn("its manifest says", err)
        self.assertFalse((folder / "target/packages").exists())
        # a folder that is not there, and a file in its place, hold no archive
        for nothing in (self.work / "missing", write(self.work / "file")):
            code, _, err = self.build(folder, "--offline", "--archives", str(nothing))
            self.assertEqual(code, 1)
            self.assertIn("its archive is not here", err)
        self.assertEqual(self.fake.calls, [])

    def test_a_package_folder_in_target_is_never_trusted(self):
        # As a cloned project could ship it: the right name and version, and other code.
        folder = self.with_package(self.packed("1.2.3", "pub fn good() {}\n"))
        package = folder / "target/packages/extra-1.2.3"
        write(package / "Rattle.json", json.dumps({"name": "extra", "version": "1.2.3", "crates": {
            "extra": {"path": ".", "deps": ["std"]}}}))
        write(package / "src/lib.rt", "pub fn bad() {}\n")
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertEqual((package / "src/lib.rt").read_text(), "pub fn good() {}\n")
        # A changed file, one more file and a missing one are put right, and the archive is not fetched again.
        for change in (lambda: write(package / "src/lib.rt", "pub fn bad() {}\n"),
                       lambda: write(package / "src/more.rt", "pub fn bad() {}\n"),
                       lambda: (package / "src/lib.rt").unlink()):
            change()
            code, _, err = self.build(folder)
            self.assertEqual(code, 0, err)
            self.assertNotIn("Downloading", err)
            self.assertEqual((package / "src/lib.rt").read_text(), "pub fn good() {}\n")
            self.assertFalse((package / "src/more.rt").exists())
        # So is a changed archive.
        write(folder / "target/packages/extra-1.2.3.zip", "not the archive")
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertIn("Downloading", err)
        # An unchanged folder is left as it is, so that nothing is compiled for no reason.
        before = (package / "src/lib.rt").stat().st_mtime_ns
        code, _, err = self.build(folder)
        self.assertEqual((code, (package / "src/lib.rt").stat().st_mtime_ns), (0, before), err)

    @unittest.skipIf(os.name == "nt", "a link needs a right of its own on Windows")
    def test_a_link_in_the_place_of_a_package_or_its_file_is_replaced(self):
        folder = self.with_package(self.packed("1.2.3", "pub fn good() {}\n"))
        package = folder / "target/packages/extra-1.2.3"
        self.assertEqual(self.build(folder)[0], 0)
        away = self.work / "away"
        shutil.copytree(package, away)
        shutil.rmtree(package)
        package.symlink_to(away, target_is_directory=True)
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertFalse(package.is_symlink())
        self.assertTrue((away / "src/lib.rt").is_file(), "what the link led to is not ours to delete")
        (package / "src/lib.rt").unlink()
        (package / "src/lib.rt").symlink_to(away / "src/lib.rt")
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertFalse((package / "src/lib.rt").is_symlink())

    def test_a_name_or_version_that_would_leave_the_folder_is_refused(self):
        good = self.packed("1.2.3", "pub fn good() {}\n")
        for name, version in (("extra", "../../../away"), ("extra", "1.2.3/../x"), ("extra", "1.2.3\n"),
                              ("extra", "/tmp/x"), ("../extra", "1.2.3"), ("extra\n", "1.2.3")):
            folder = self.with_package(dict(good, version=version), name)
            code, _, err = self.build(folder)
            self.assertEqual(code, 1, (name, version))
            self.assertIn("a name has only lowercase letters", err)
            self.assertFalse((folder / "target/packages").exists(), (name, version))
            shutil.rmtree(folder)


class Windows(Base):
    """The Windows compiler's command line is the one of its package's build.cmd."""

    windows = True

    def test_the_program_is_an_exe_built_baseline_for_windows_with_every_library_in_sight(self):
        folder = self.project()
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        command, = self.fake.commands("build")
        self.assertEqual(command[1:4], ["build", "--unproved", "--baseline"])
        self.assertEqual(command[command.index("--target") + 1], "x86_64-windows")
        self.assertTrue(command[command.index("--output") + 1].endswith(".hello.part.exe"))
        self.assertEqual(command[-1], "hello=src/main.rt," + ",".join(STD))
        self.assertTrue((folder / "target/debug/hello.exe").is_file())
        self.assertEqual(Path(command[0]).name, "rattle.exe")

    def test_a_library_above_another_gets_the_interface_of_the_one_below(self):
        folder = self.two_crates()
        self.build(folder, "--lib")
        second = self.fake.commands("object")[1]
        self.assertIn("target/debug/app_a.rti", second)
        self.assertEqual(second[-1], "crates/app_b/src/lib.rt")

    def test_release_is_refused_there_before_anything_runs(self):
        folder = self.project()
        code, _, err = self.build(folder, "--release")
        self.assertEqual(code, 1)
        self.assertIn("not available for Windows", err)
        self.assertEqual(self.fake.calls, [])

    def test_the_steps_for_a_library_name_the_target_and_the_baseline_generator(self):
        folder = self.project("tiny")
        (folder / "src/main.rt").unlink()
        write(folder / "src/lib.rt", "pub fn f() {}\n")
        self.build(folder)
        for command in self.fake.commands("interface") + self.fake.commands("bodies"):
            self.assertEqual(command[command.index("--target") + 1], "x86_64-windows")
        obj, = self.fake.commands("object")
        self.assertIn("--baseline", obj)
        self.assertIn("x86_64-windows", obj)
        self.assertEqual(obj[-1], "src/lib.rt")  # the baseline generator takes the source, not the bodies
        self.assertFalse([a for a in obj if a.endswith(".rtb") or a.endswith(".rtg")])


@unittest.skipUnless(POSIX, "the stand-in makes a shell script as the program")
class Run(Base):
    def test_run_builds_then_starts_the_program_and_returns_its_status(self):
        folder = self.project()
        self.fake.program_text = 'echo "$@" > "${0%/*}/args.txt"; exit 3'
        code, _, err = self.run_in(folder, "run", "--compiler", str(self.compiler), "--", "a", "b c")
        self.assertEqual(code, 3)
        self.assertEqual((folder / "target/debug/args.txt").read_text().strip(), "a b c")
        self.assertIn("Running `target/debug/hello`", err)
        self.assertIn("process didn't exit successfully: `target/debug/hello` (exit status: 3)", err)

    def test_a_program_that_succeeds_prints_no_error_and_a_second_run_builds_nothing(self):
        folder = self.project()
        code, _, err = self.run_in(folder, "run", "--compiler", str(self.compiler))
        self.assertEqual(code, 0)
        self.assertNotIn("error", err)
        self.run_in(folder, "run", "--compiler", str(self.compiler))
        self.assertEqual(len(self.fake.calls), 1)

    def test_a_signal_is_named_and_exits_101_as_cargo_does(self):
        folder = self.project()
        self.fake.program_text = "kill -SEGV $$"
        code, _, err = self.run_in(folder, "run", "--compiler", str(self.compiler))
        self.assertEqual(code, 101)
        self.assertIn("(signal: 11, SIGSEGV)", err)

    def test_run_with_lib_is_refused(self):
        folder = self.project()
        code, _, err = self.run_in(folder, "run", "--lib", "--compiler", str(self.compiler))
        self.assertEqual(code, 1)
        self.assertIn("no program to run", err)

    def test_a_failed_build_runs_nothing(self):
        folder = self.project()
        self.fake.fail_on = "build"
        code, _, err = self.run_in(folder, "run", "--compiler", str(self.compiler))
        self.assertEqual(code, 101)
        self.assertNotIn("Running", err)

    def test_two_programs_need_a_name_and_a_library_alone_cannot_run(self):
        folder = self.two_crates()
        write(folder / "crates/app_b/src/main.rt", "fn main() {}\n")
        write(folder / "crates/app_b/src/lib.rt")
        (folder / "crates/app_b/src/lib.rt").unlink()
        manifest = json.loads((folder / "Rattle.json").read_text())
        manifest["crates"]["app_b"]["deps"] = ["std"]
        manifest["crates"]["app"]["deps"] = ["std", "app_a"]
        write(folder / "Rattle.json", json.dumps(manifest))
        code, _, err = self.run_in(folder, "run", "--compiler", str(self.compiler))
        self.assertEqual(code, 1)
        self.assertIn("use --bin NAME", err)
        self.assertIn("app, app_b", err)
        code, _, err = self.run_in(folder, "run", "--compiler", str(self.compiler), "--bin", "app_b")
        self.assertEqual(code, 0, err)

    def test_a_program_is_started_with_no_shell(self):
        folder = self.project()
        self.fake.program_text = "exit 0"
        popen = subprocess.Popen
        started = []

        def spy(command, *a, **k):
            started.append((command, k))
            return popen(command, *a, **k)
        with mock.patch.object(cargo_rattle.subprocess, "Popen", spy):
            self.run_in(folder, "run", "--compiler", str(self.compiler), "--", "x; echo hi")
        command, kwargs = started[-1]
        self.assertIsInstance(command, list)
        self.assertEqual(command[1:], ["x; echo hi"])
        self.assertFalse(kwargs.get("shell"))


class Clean(Base):
    def test_clean_removes_target_and_counts(self):
        folder = self.two_crates()
        self.build(folder)
        code, _, err = self.run_in(folder, "clean")
        self.assertEqual(code, 0, err)
        self.assertRegex(err, r"Removed \d+ files, [\d.]+(B|KiB) total")
        self.assertFalse((folder / "target").exists())
        self.assertTrue((folder / "src/main.rt").is_file())
        self.assertTrue((folder / "crates/app_a/src/lib.rt").is_file())

    def test_release_clean_leaves_debug(self):
        folder = self.project()
        self.build(folder)
        self.build(folder, "--release")
        self.run_in(folder, "clean", "--release")
        self.assertTrue((folder / "target/debug").is_dir())
        self.assertFalse((folder / "target/release").exists())

    def test_clean_needs_no_compiler_and_no_target(self):
        folder = self.project()
        code, _, err = self.run_in(folder, "clean")
        self.assertEqual(code, 0, err)
        self.assertIn("Removed 0 files", err)

    def test_clean_of_a_package_with_a_broken_crate_list_still_works(self):
        folder = self.project()
        (folder / "target").mkdir()
        write(folder / "target/x", "x")
        write(folder / "Rattle.json", '{"name": "hello", "version": "0.1.0", "crates": 3}')
        self.assertEqual(self.run_in(folder, "clean")[0], 0)
        self.assertFalse((folder / "target").exists())

    @unittest.skipUnless(POSIX, "a link needs rights on Windows")
    def test_a_target_that_is_a_link_is_unlinked_and_what_it_points_to_stays(self):
        folder = self.project()
        elsewhere = self.tmp / "elsewhere"
        write(elsewhere / "keep.txt", "mine")
        os.symlink(elsewhere, folder / "target")
        self.run_in(folder, "clean")
        self.assertFalse((folder / "target").exists())
        self.assertEqual((elsewhere / "keep.txt").read_text(), "mine")

    def test_a_read_only_file_does_not_stop_clean(self):
        folder = self.project()
        write(folder / "target/debug/x", "x")
        (folder / "target/debug/x").chmod(stat.S_IREAD)
        self.run_in(folder, "clean")
        self.assertFalse((folder / "target").exists())


@unittest.skipUnless(os.name == "nt", "cargo-rattle.cmd and launcher.rs are for Windows")
class WindowsStarters(unittest.TestCase):
    """A project that you cloned must not be able to supply the Python that starts the tool."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cargo-rattle-start-")
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name).resolve()
        self.tool = self.tmp / "tool"
        self.tool.mkdir()
        shutil.copy(SCRIPT, self.tool / "cargo-rattle")
        shutil.copy(SCRIPT.parent / "cargo-rattle.cmd", self.tool / "cargo-rattle.cmd")
        self.project = self.tmp / "stranger"
        self.project.mkdir()
        # the planted programs: copies of a real Python, which would answer if they were started
        for name in ("python.exe", "py.exe"):
            shutil.copy(sys.executable, self.project / name)
        system = os.environ.get("SystemRoot", "C:\\Windows")
        self.path = ";".join([system + "\\System32", system])

    def start(self, program, path=None, cwd=None):
        env = dict(os.environ, PATH=path if path is not None else self.path)
        env.pop("NoDefaultCurrentDirectoryInExePath", None)
        return subprocess.run([str(program), "--version"], cwd=cwd or self.project, env=env,
                              capture_output=True, text=True, timeout=60)

    def refused(self, done):
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("this needs Python 3.11", done.stderr)
        self.assertNotIn("cargo rattle 0", done.stdout)

    def test_the_cmd_does_not_take_a_python_from_the_current_folder(self):
        self.refused(self.start(self.tool / "cargo-rattle.cmd"))
        # nor through a relative or empty entry of PATH, which means the current folder
        for entry in (".", "", "..\\stranger"):
            self.refused(self.start(self.tool / "cargo-rattle.cmd", self.path + ";" + entry))

    def test_the_cmd_takes_a_python_from_an_absolute_folder_of_path(self):
        done = self.start(self.tool / "cargo-rattle.cmd", self.path + ";" + str(Path(sys.executable).parent),
                          cwd=self.tool)
        self.assertEqual((done.returncode, done.stdout.strip()), (0, "cargo rattle " + cargo_rattle.VERSION),
                         done.stderr)

    def test_the_cmd_takes_the_python_beside_it_first(self):
        shutil.copytree(Path(sys.executable).parent, self.tool / "python",
                        ignore=shutil.ignore_patterns("Lib", "Scripts", "Doc", "include", "libs", "tcl", "Tools"))
        done = self.start(self.tool / "cargo-rattle.cmd")
        self.assertEqual(done.returncode, 0, done.stderr)

    @unittest.skipUnless(shutil.which("rustc"), "needs rustc to build the launcher")
    def test_the_launcher_does_not_take_a_python_from_the_current_folder(self):
        exe = self.tool / "cargo-rattle.exe"
        built = subprocess.run(["rustc", "--edition", "2021", "-O", "-C", "panic=abort",
                                str(SCRIPT.parent / "windows" / "launcher.rs"), "-o", str(exe)],
                               capture_output=True, text=True, timeout=300)
        self.assertEqual(built.returncode, 0, built.stderr)
        self.refused(self.start(exe))
        for entry in (".", "", "..\\stranger"):
            self.refused(self.start(exe, self.path + ";" + entry))
        done = self.start(exe, self.path + ";" + str(Path(sys.executable).parent), cwd=self.tool)
        self.assertEqual((done.returncode, done.stdout.strip()), (0, "cargo rattle " + cargo_rattle.VERSION),
                         done.stderr)


class StartingTheCompiler(unittest.TestCase):
    def test_a_compiler_that_cannot_be_started_is_said_in_words_and_not_as_a_traceback(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(SystemExit) as stopped:
                cargo_rattle.run_compiler([str(Path(tmp) / "no-such-rattle"), "build"], tmp)
        self.assertIn("could not start the compiler", str(stopped.exception.code))

    def test_a_real_process_gives_its_status_and_both_streams(self):
        with tempfile.TemporaryDirectory() as tmp:
            code = "import sys; print('out'); print('err', file=sys.stderr); sys.exit(3)"
            status, out, err = cargo_rattle.run_compiler([sys.executable, "-c", code], tmp)
        self.assertEqual((status, out.strip(), err.strip()), (3, "out", "err"))


class Streams(Base):
    def test_a_console_that_cannot_show_a_letter_does_not_stop_the_build(self):
        """On Windows a pipe is in cp1252, which has no Chinese: the text must be escaped, not raise."""
        folder = self.work / "\u65e5\u672c"
        self.run_in(self.work, "new", folder.name, "--name", "nihon")
        import io
        stderr = io.TextIOWrapper(open(os.devnull, "wb"), encoding="cp1252", errors="strict")
        self.addCleanup(stderr.close)
        with mock.patch.object(sys, "stderr", stderr), mock.patch.object(sys, "stdout", stderr):
            with _cwd(folder):
                cargo_rattle.sys.argv = ["cargo-rattle", "build", "--compiler", str(self.compiler)]
                cargo_rattle.main()
            stderr.flush()


REAL = os.environ.get("RATTLE_COMPILER")


@unittest.skipUnless(REAL and POSIX, "needs $RATTLE_COMPILER, a compiler package for Linux")
class RealCompiler(unittest.TestCase):
    """new, run, an edit, run, a type error, and a program with two dependencies, with the real compiler."""

    def cargo(self, folder, *argv):
        return subprocess.run([sys.executable, str(SCRIPT), *argv], cwd=folder, capture_output=True,
                              text=True, encoding="utf-8")

    def test_from_new_to_a_running_program(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            done = self.cargo(tmp, "new", "hello")
            self.assertEqual(done.returncode, 0, done.stderr)
            folder = tmp / "hello"
            done = self.cargo(folder, "run")
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(done.stdout, "Hello, Rattle! Twice 21 is 42.\n")
            self.assertEqual(done.stderr.count("nothing was proved"), 1)
            source = folder / "src/main.rt"
            source.write_text(source.read_text(encoding="utf-8").replace("Hello", "Servus"), encoding="utf-8")
            self.assertEqual(self.cargo(folder, "run").stdout, "Servus, Rattle! Twice 21 is 42.\n")
            source.write_text(source.read_text(encoding="utf-8").replace("double(21)", 'double("x")'),
                              encoding="utf-8")
            done = self.cargo(folder, "build")
            self.assertEqual(done.returncode, 101)
            self.assertIn("expected `u8`, found `&str`", done.stderr)
            self.assertEqual(self.cargo(folder, "check").returncode, 101)

    def test_a_program_with_two_dependencies(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "app"
            self.assertEqual(self.cargo(Path(tmp), "new", "app").returncode, 0)
            write(folder / "crates/app_greet/src/lib.rt",
                  'pub fn greet(who: &str) -> String {\n    format!("Hello, {}", who)\n}\n')
            write(folder / "crates/app_shout/src/lib.rt",
                  "pub fn shout(text: &str) -> String {\n    text.to_uppercase()\n}\n")
            write(folder / "src/main.rt", 'fn main() {\n    println!("{}", app_shout::shout('
                                          '&app_greet::greet("two crates")));\n}\n')
            write(folder / "Rattle.json", json.dumps({"name": "app", "version": "0.1.0", "crates": {
                "app": {"path": ".", "deps": ["std", "app_greet", "app_shout"]},
                "app_greet": {"path": "crates/app_greet", "deps": ["std"]},
                "app_shout": {"path": "crates/app_shout", "deps": ["std"]}}}))
            done = self.cargo(folder, "run")
            self.assertEqual((done.returncode, done.stdout), (0, "HELLO, TWO CRATES\n"), done.stderr)

    def test_check_and_build_agree_on_the_crates_of_the_standard_library(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "app"
            self.assertEqual(self.cargo(Path(tmp), "new", "app").returncode, 0)
            for name, status in (("os", 0), ("heap", 0), ("alloc", 101)):
                write(folder / "src/main.rt", "use %s as below;\nfn main() {}\n" % name)
                write(folder / "Rattle.json", json.dumps({"name": "app", "version": "0.1.0", "crates": {
                    "app": {"path": ".", "deps": ["std"] + [name] * (status == 0)}}}))
                for command in ("build", "check"):
                    done = self.cargo(folder, command)
                    self.assertEqual(done.returncode, status, (name, command, done.stderr))


if __name__ == "__main__":
    unittest.main()
