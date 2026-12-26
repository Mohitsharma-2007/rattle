# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `build`, `run`, `check`, `test` and `clean` in a workspace: which members they take, the
`target` that the members share, and what two members may not both write.

The compiler is the stand-in of test_build.py, whose programs are shell scripts, so the tests that start one
are skipped on Windows. The last layer runs the real compiler, only when $RATTLE_COMPILER names a package.

Run: python3 -m unittest discover -s tests -v
"""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from test_build import POSIX, REAL, Base, write
from test_cargo_rattle import SCRIPT
from test_package_targets import ByName


def member(folder, name, main=None, lib=None, packages=None, deps=()):
    """A package of one crate, a program (`main`) or a library (`lib`)."""
    manifest = {"name": name, "version": "0.1.0",
                "crates": {name: {"path": ".", "deps": ["std", *deps]}}}
    if packages:
        manifest["packages"] = packages
    write(folder / "Rattle.json", json.dumps(manifest))
    if main is not None:
        write(folder / "src/main.rt", main)
    if lib is not None:
        write(folder / "src/lib.rt", lib)
    return folder


def workspace(root, **more):
    """Two programs, one of which uses the member `util`, a library with a test."""
    root = Path(root)
    write(root / "Rattle.json", json.dumps({"workspace": dict({"members": ["apps/*", "util"]}, **more)}))
    member(root / "util", "util", lib="pub fn twice(n: u8) -> u8 {\n    n.wrapping_mul(2)\n}\n")
    write(root / "util/tests/basic.rt", "fn main() {\n    assert!(util::twice(4) == 8);\n}\n")
    member(root / "apps/one", "one", deps=["util"],
           packages={"util": {"version": "0.1.0", "path": "../../util"}},
           main='fn main() {\n    println!("one {}", util::twice(3));\n}\n')
    member(root / "apps/two", "two", main='fn main() {\n    println!("two");\n}\n')
    write(root / "apps/two/tests/basic.rt", "fn main() {\n    assert!(1 < 2);\n}\n")
    return root


class InWorkspace(Base):
    def setUp(self):
        super().setUp()
        self.root = workspace(self.work / "ws")
        self.debug = self.root / "target/debug"

    def cargo(self, folder, *argv):
        return self.run_in(self.root / folder, argv[0], "--compiler", str(self.compiler), *argv[1:])

    def good(self, folder, *argv):
        code, out, err = self.cargo(folder, *argv)
        self.assertEqual(code, 0, out + err)
        return out, err

    def refused(self, folder, *argv):
        del self.fake.calls[:]
        code, out, err = self.cargo(folder, *argv)
        self.assertEqual(code, 1, out + err)
        self.assertEqual(self.fake.calls, [])
        return err

    def programs(self):
        return [c[c.index("--crate-name") + 1] for c in self.fake.commands("build")]


class Build(InWorkspace):
    def test_the_root_builds_every_member_into_one_target(self):
        _, err = self.good(".", "build")
        self.assertEqual(self.programs(), ["one", "two"])
        for made in ("one", "two", "util.rti", "util.rto"):
            self.assertTrue((self.debug / made).is_file(), made)
        for folder in ("apps/one", "apps/two", "util"):
            self.assertFalse((self.root / folder / "target").exists())
        self.assertEqual(err.count("Finished"), 1)
        self.assertEqual(err.count("nothing was proved"), 1)
        del self.fake.calls[:]
        self.good(".", "build")
        self.assertEqual(self.fake.calls, [])

    def test_each_member_is_compiled_from_its_own_folder(self):
        self.good(".", "build")
        self.assertEqual({cwd for c, cwd in self.fake.calls if c[1] == "build"},
                         {self.root / "apps/one", self.root / "apps/two"})

    def test_a_member_builds_only_itself_and_what_it_needs_into_the_shared_target(self):
        self.good("apps/two", "build")
        self.assertEqual(self.programs(), ["two"])
        self.assertTrue((self.debug / "two").is_file())
        self.assertFalse((self.root / "apps/two/target").exists())
        self.good("apps/two/src", "build")  # and from a folder below it
        self.assertEqual(self.programs(), ["two"])

    def test_the_options_pick_members(self):
        for folder, argv, built in ((".", ["-p", "two"], ["two"]), (".", ["-p", "apps/one"], ["one"]),
                                    ("util", ["--workspace"], ["one", "two"]),
                                    (".", ["--workspace", "--exclude", "one"], ["two"])):
            del self.fake.calls[:]
            self.run_in(self.root, "clean")
            self.good(folder, "build", *argv)
            self.assertEqual(self.programs(), built, argv)
        self.assertIn("no member", self.refused(".", "build", "-p", "three"))

    def test_default_members_are_what_the_root_builds(self):
        workspace(self.root, **{"default-members": ["apps/two"]})
        self.good(".", "build")
        self.assertEqual(self.programs(), ["two"])

    def test_the_manifest_path_may_name_the_root(self):
        code, _, err = self.run_in(self.tmp, "build", "--compiler", str(self.compiler), "-p", "two",
                                   "--manifest-path", str(self.root / "Rattle.json"))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.programs(), ["two"])

    def test_target_dir_holds_all_members(self):
        self.good(".", "build", "--target-dir", str(self.tmp / "out"))
        self.assertTrue((self.tmp / "out/debug/one").is_file() and (self.tmp / "out/debug/two").is_file())
        self.assertFalse((self.root / "target").exists())

    def test_a_named_target_is_built_in_the_members_that_have_it(self):
        self.good(".", "build", "--bin", "two")
        self.assertEqual(self.programs(), ["two"])
        del self.fake.calls[:]
        self.good(".", "build", "--lib")
        self.assertEqual(self.fake.steps(), ["interface", "bodies", "object"])
        for argv, words in ((["--bin", "x"], "a program named `x`: one, two, util"),
                            (["--example", "x"], "an example named `x`"), (["--examples"], "an example:")):
            self.assertIn("none of the selected members has " + words, self.refused(".", "build", *argv))

    def test_check_reads_every_member(self):
        self.good(".", "check")
        self.assertEqual(sorted(c[c.index("--crate-name") + 1] for c in self.fake.commands("bodies")),
                         ["one", "two", "util"])
        self.assertFalse(self.debug.exists())

    def test_a_failure_stops_the_command(self):
        self.fake.fail_on = "build"
        self.assertEqual(self.cargo(".", "build")[0], 101)
        self.assertEqual(self.programs(), ["one"])

    def test_every_member_is_read_before_the_first_is_built(self):
        member(self.root / "apps/two", "two", deps=["nothere"])
        self.assertIn("nothere", self.refused(".", "build"))

    def test_a_member_that_bazel_builds_is_left_out_unless_it_is_named(self):
        write(self.root / "apps/three/Rattle.json", '{"packages": {}}')
        _, err = self.good(".", "build")
        self.assertIn("Skipping apps/three", err)
        self.assertEqual(self.programs(), ["one", "two"])
        self.assertIn("no `crates`", self.refused(".", "build", "-p", "apps/three"))
        self.assertIn("no `crates`", self.refused("apps/three", "build"))
        self.good("apps/three", "build", "--workspace")
        write(self.root / "alone/Rattle.json", '{"workspace": {"members": ["x"]}}')
        write(self.root / "alone/x/Rattle.json", '{"packages": {}}')
        self.assertIn("nothing to build here", self.refused("alone", "build"))

    def test_a_folder_that_is_no_member_is_refused_and_an_excluded_one_is_its_own(self):
        member(self.root / "extra", "extra", main="fn main() {}\n")
        self.assertIn("not one of its members", self.refused("extra", "build"))
        workspace(self.root, exclude=["extra"])
        self.good("extra", "build")
        self.assertTrue((self.root / "extra/target/debug/extra").is_file())
        self.assertFalse((self.root / "target").exists())

    def test_members_that_disagree_about_a_package_are_refused(self):
        member(self.root / "other", "util", lib="")
        member(self.root / "apps/two", "two", main="fn main() {}\n", deps=["util"],
               packages={"util": {"version": "0.1.0", "path": "../../other"}})
        self.assertIn("disagree about 1 package", self.refused(".", "build"))

    def test_outside_a_workspace_the_options_mean_the_package_itself(self):
        folder = self.project()
        for argv in (["--workspace"], ["-p", "hello"]):
            self.assertEqual(self.build(folder, *argv)[0], 0)
        code, _, err = self.build(folder, "-p", "other")
        self.assertEqual((code, "is not in a workspace" in err), (1, True), err)

    @unittest.skipUnless(POSIX, "a link needs rights on Windows")
    def test_a_shared_target_that_is_a_link_is_refused(self):
        (self.tmp / "elsewhere").mkdir()
        os.symlink(self.tmp / "elsewhere", self.root / "target")
        self.refused("apps/two", "build")
        self.assertEqual(list((self.tmp / "elsewhere").iterdir()), [])


class SameOutput(InWorkspace):
    def test_two_programs_with_one_name_are_not_built_together(self):
        for name in ("one", "two"):
            write(self.root / "apps" / name / "src/bin/tool.rt", "fn main() {}\n")
        err = self.refused(".", "build")
        self.assertIn("would both be built as", err)
        self.assertIn("-p", err)
        self.good(".", "build", "-p", "one")
        self.good(".", "build", "-p", "two")
        self.good(".", "check")  # it makes no program

    def test_two_libraries_with_one_name_are_not_built_together(self):
        for name in ("one", "two"):
            manifest = json.loads((self.root / "apps" / name / "Rattle.json").read_text(encoding="utf-8"))
            manifest["crates"]["shared"] = {"path": "shared", "deps": ["std"]}
            write(self.root / "apps" / name / "Rattle.json", json.dumps(manifest))
            write(self.root / "apps" / name / "shared/src/lib.rt", "pub fn %s() {}\n" % name)
        self.assertIn("shared.rto", self.refused(".", "build"))
        self.good(".", "build", "--bin", "two")  # no library is left behind, so nothing is replaced

    def test_a_library_that_two_members_use_is_one_library(self):
        manifest = json.loads((self.root / "apps/one/Rattle.json").read_text(encoding="utf-8"))
        manifest["crates"]["core1"] = {"path": "core1", "deps": ["std", "util"]}
        write(self.root / "apps/one/Rattle.json", json.dumps(manifest))
        write(self.root / "apps/one/core1/src/lib.rt", "pub fn f() {}\n")
        self.good(".", "build")
        self.assertEqual([c[c.index("--crate-name") + 1] for c in self.fake.commands("object")],
                         ["util", "core1"])


@unittest.skipUnless(POSIX, "the stand-in programs are shell scripts")
class Start(InWorkspace):
    def setUp(self):
        super().setUp()
        self.fake.__class__ = ByName
        self.fake.texts = {"one": "exit 11", "two": "exit 12"}

    def test_run_needs_one_program(self):
        err = self.refused(".", "run")
        self.assertIn("one (one), two (two)", err)
        self.assertIn("-p", err)
        for folder, argv, code in ((".", ["-p", "two"], 12), (".", ["--bin", "one"], 11),
                                   ("apps/two", [], 12), (".", ["--workspace", "--exclude", "one"], 12)):
            self.assertEqual(self.cargo(folder, "run", *argv)[0], code, argv)
        self.assertIn("no program", self.refused("util", "run"))
        self.assertIn("none of the selected members has a program named",
                      self.refused(".", "run", "--bin", "x"))
        self.assertIn("--lib has no program", self.refused(".", "run", "--lib"))

    def test_the_program_runs_in_the_folder_that_you_are_in(self):
        self.fake.texts["two"] = 'pwd > "%s"' % (self.tmp / "where")
        self.good(".", "run", "-p", "two")
        self.assertEqual((self.tmp / "where").read_text(encoding="utf-8").strip(), str(self.root))

    def test_two_members_with_a_test_of_one_name_each_run_their_own(self):
        self.fake.texts.update(test_util_basic="exit 0", test_two_basic="echo mine; exit 1")
        code, out, err = self.cargo(".", "test")
        self.assertEqual(code, 101, out + err)
        self.assertIn("test util/tests/basic.rt ... ok", out)
        self.assertIn("test apps/two/tests/basic.rt ... FAILED", out)
        self.assertIn("mine", out)
        self.assertTrue((self.debug / "tests/util/basic").is_file())
        self.assertTrue((self.debug / "tests/two/basic").is_file())


class Clean(InWorkspace):
    def test_clean_removes_the_shared_target(self):
        for folder in (".", "apps/two"):
            self.good(".", "build")
            self.assertEqual(self.run_in(self.root / folder, "clean")[0], 0)
            self.assertFalse((self.root / "target").exists())
        self.assertTrue((self.root / "apps/two/src/main.rt").is_file())


@unittest.skipUnless(REAL and POSIX, "needs $RATTLE_COMPILER, a compiler package for Linux")
class RealCompiler(unittest.TestCase):
    def cargo(self, folder, *argv):
        return subprocess.run([sys.executable, str(SCRIPT), *argv], cwd=folder, capture_output=True,
                              text=True, encoding="utf-8")

    def test_the_sample_workspace(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = workspace(Path(tmp).resolve() / "ws")
            for command in ("build", "check"):
                done = self.cargo(root, command)
                self.assertEqual(done.returncode, 0, done.stderr)
            again = self.cargo(root, "build")
            self.assertNotIn("Compiling", again.stderr)
            for argv, text in ((["-p", "one"], "one 6\n"), (["--bin", "two"], "two\n")):
                done = self.cargo(root, "run", *argv)
                self.assertEqual((done.returncode, done.stdout), (0, text), done.stderr)
            done = self.cargo(root, "test")
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertIn("2 passed", done.stdout)


if __name__ == "__main__":
    unittest.main()
