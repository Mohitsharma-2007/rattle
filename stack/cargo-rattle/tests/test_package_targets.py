# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for the programs that a package's folders hold: `src/bin/`, `examples/` and `tests/`, as
`build`, `run`, `check` and `test` find them.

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
from unittest import mock

from test_build import POSIX, REAL, Base, Fake, write
from test_cargo_rattle import SCRIPT, cargo_rattle


def sample(folder):
    """A package with a library, one integration test, one example and two programs."""
    folder = Path(folder)
    write(folder / "Rattle.json", json.dumps({"name": "tiny", "version": "0.1.0", "crates": {
        "tiny": {"path": ".", "deps": ["std"]}}}))
    write(folder / "src/lib.rt", "pub fn twice(n: u8) -> u8 {\n    hidden(n)\n}\n\n"
                                 "fn hidden(n: u8) -> u8 {\n    n.wrapping_mul(2)\n}\n")
    write(folder / "tests/api.rt", "fn main() {\n    assert!(tiny::twice(21) == 42);\n}\n")
    write(folder / "examples/hello.rt", 'fn main() {\n    println!("example {}", tiny::twice(4));\n}\n')
    write(folder / "src/bin/a.rt", 'fn main() {\n    println!("program a");\n}\n')
    write(folder / "src/bin/b.rt", 'fn main() {\n    println!("program b {}", tiny::twice(3));\n}\n')
    return folder


class ByName(Fake):
    """The stand-in, with another script for each crate name."""

    def __init__(self, texts):
        super().__init__()
        self.texts = texts

    def __call__(self, command, cwd):
        self.program_text = self.texts.get(command[command.index("--crate-name") + 1], "exit 0")
        return super().__call__(command, cwd)


class Targets(Base):
    def setUp(self):
        super().setUp()
        self.folder = sample(self.work / "tiny")

    def cargo(self, *argv):
        return self.run_in(self.folder, argv[0], "--compiler", str(self.compiler), *argv[1:])

    def programs_built(self):
        return [c[c.index("--crate-name") + 1] for c in self.fake.commands("build")]

    def scripts(self, **texts):
        fake = ByName(texts)
        patcher = mock.patch.object(cargo_rattle, "run_compiler", fake)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.fake = fake


class Build(Targets):
    def test_build_makes_the_programs_of_src_bin_and_no_example_and_no_test(self):
        code, _, err = self.cargo("build")
        self.assertEqual(code, 0, err)
        self.assertEqual(self.programs_built(), ["bin_a", "bin_b"])
        made = sorted(p.name for p in (self.folder / "target/debug").iterdir() if p.suffix == "")
        self.assertEqual(made, [".fingerprint", "a", "b"])

    def test_an_example_sees_the_library_as_another_crate_and_goes_to_its_own_folder(self):
        code, _, err = self.cargo("build", "--example", "hello")
        self.assertEqual(code, 0, err)
        command, = self.fake.commands("build")
        self.assertEqual(command[-2:], ["tiny=src/lib.rt,core,alloc,std",
                                        "example_hello=examples/hello.rt,core,std,tiny"])
        self.assertTrue((self.folder / "target/debug/examples/hello").is_file())

    def test_examples_builds_all_of_them_and_a_folder_with_main_is_one(self):
        write(self.folder / "examples/big/main.rt", "fn main() {}\n")
        write(self.folder / "examples/big/part.rt", "")
        write(self.folder / "examples/shared/mod.rt", "")
        code, _, err = self.cargo("build", "--examples")
        self.assertEqual(code, 0, err)
        self.assertEqual(self.programs_built(), ["example_big", "example_hello"])

    def test_check_reads_an_example_and_makes_no_program(self):
        code, _, err = self.cargo("check", "--example", "hello")
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.steps(), ["interface", "bodies"] * 2)

    def test_an_example_is_built_again_when_it_or_the_library_changes_and_not_otherwise(self):
        self.cargo("build", "--example", "hello")
        self.cargo("build", "--example", "hello")
        self.assertEqual(len(self.fake.calls), 1)
        write(self.folder / "examples/hello.rt", "fn main() { }\n")
        self.cargo("build", "--example", "hello")
        self.assertEqual(len(self.fake.calls), 2)
        write(self.folder / "src/lib.rt", "pub fn twice(n: u8) -> u8 { n }\n")
        self.cargo("build", "--example", "hello")
        self.assertEqual(len(self.fake.calls), 3)

    def test_an_example_may_have_the_name_of_a_crate_and_a_dash(self):
        write(self.folder / "examples/tiny.rt", "fn main() {}\n")
        write(self.folder / "examples/two-words.rt", "fn main() {}\n")
        write(self.folder / "examples/two_words.rt", "fn main() {}\n")
        code, _, err = self.cargo("build", "--examples")
        self.assertEqual(code, 0, err)
        names = self.programs_built()
        self.assertEqual(len(set(names)), 4, names)
        self.assertEqual(sorted(p.name for p in (self.folder / "target/debug/examples").iterdir()),
                         ["hello", "tiny", "two-words", "two_words"])

    def test_a_module_named_bin_is_no_folder_of_programs(self):
        write(self.folder / "src/bin.rt", "pub mod a;\npub mod b;\n")
        code, _, err = self.cargo("build")
        self.assertEqual(code, 0, err)
        self.assertEqual(self.programs_built(), [])

    def test_the_folders_of_a_dependency_are_not_read(self):
        app = self.project("app", extra={"packages": {"tiny": {"version": "0.1.0", "path": "../tiny"}},
                                         "crates": {"app": {"path": ".", "deps": ["std", "tiny"]}}})
        write(app / "tests/uses.rt", "fn main() {}\n")
        code, _, err = self.run_in(app, "build", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.programs_built(), ["app"])
        code, _, err = self.run_in(app, "test", "--no-run", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.calls[-1][0][-1], "test_uses=tests/uses.rt,core,std,tiny")

    def with_test_deps(self, test_deps):
        """The sample, beside a package `checks` that only `test_deps` may name."""
        write(self.work / "checks/Rattle.json", json.dumps({"name": "checks", "version": "0.1.0", "crates": {
            "checks": {"path": ".", "deps": ["std"]}}}))
        write(self.work / "checks/src/lib.rt", "pub fn even(n: u8) -> bool {\n    n % 2 == 0\n}\n")
        manifest = json.loads((self.folder / "Rattle.json").read_text(encoding="utf-8"))
        manifest["packages"] = {"checks": {"version": "0.1.0", "path": "../checks"}}
        manifest["crates"]["tiny"]["test_deps"] = test_deps
        write(self.folder / "Rattle.json", json.dumps(manifest))

    def test_only_tests_and_examples_see_the_test_deps(self):
        self.with_test_deps(["checks", "std", "tiny"])
        for argv, last in ((["test", "--no-run"], "test_api=tests/api.rt,core,std,tiny,checks"),
                           (["build", "--examples"], "example_hello=examples/hello.rt,core,std,tiny,checks"),
                           (["build", "--bin", "a"], "bin_a=src/bin/a.rt,core,std,tiny")):
            code, _, err = self.cargo(*argv)
            self.assertEqual(code, 0, err)
            command = self.fake.commands("build")[-1]
            self.assertEqual(command[-1], last)
            self.assertIn("tiny=src/lib.rt,core,alloc,std", command)
            self.assertEqual(any(part.startswith("checks=") for part in command), "checks" in last)

    def test_test_deps_that_cannot_be_are_refused(self):
        for test_deps, words in ((["nope"], "needs `nope`, which is neither a crate"),
                                 ("checks", "`test_deps` of the crate `tiny`"),
                                 ([1], "has to be a list of crate names")):
            with self.subTest(test_deps):
                self.with_test_deps(test_deps)
                code, _, err = self.cargo("build")
                self.assertEqual((code, words in err), (1, True), err)
        self.assertEqual(self.fake.calls, [])

    def test_the_test_deps_of_a_dependency_are_not_needed(self):
        self.with_test_deps(["checks"])
        manifest = json.loads((self.folder / "Rattle.json").read_text(encoding="utf-8"))
        del manifest["packages"]
        write(self.folder / "Rattle.json", json.dumps(manifest))
        app = self.project("app", extra={"packages": {"tiny": {"version": "0.1.0", "path": "../tiny"}},
                                         "crates": {"app": {"path": ".", "deps": ["std", "tiny"]}}})
        code, _, err = self.run_in(app, "build", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)

    def test_refusals(self):
        for file, words in (("examples/hello.rs", "two programs are named `hello`"),
                            ("src/bin/a/main.rt", "two programs are named `a`"),
                            ("tests/a b.rt", "a program is named with letters"),
                            ("src/bin/tests.rt", "is the name of a folder of the output")):
            with self.subTest(file):
                extra = write(self.folder / file, "fn main() {}\n")
                code, _, err = self.cargo("build")
                self.assertEqual(code, 1, err)
                self.assertIn(words, err)
                extra.unlink()
        self.assertEqual(self.fake.calls, [])

    def test_a_name_that_is_not_there_is_refused_with_the_names_that_are(self):
        code, _, err = self.cargo("build", "--example", "nope")
        self.assertEqual((code, "the examples are: hello" in err), (1, True), err)
        code, _, err = self.cargo("build", "--bin", "hello")
        self.assertEqual((code, "the programs are: a, b" in err), (1, True), err)

    @unittest.skipUnless(POSIX, "links need rights on Windows")
    def test_a_link_among_the_examples_is_refused(self):
        os.symlink(self.folder / "src/lib.rt", self.folder / "examples/link.rt")
        code, _, err = self.cargo("build")
        self.assertEqual(code, 1, err)
        self.assertEqual(self.fake.calls, [])


@unittest.skipUnless(POSIX, "the stand-in writes shell scripts")
class Run(Targets):
    def test_bin_and_example_each_start_the_right_program(self):
        self.scripts(bin_a="exit 11", bin_b="exit 12", example_hello="exit 13")
        for argv, status in ((["--bin", "a"], 11), (["--bin", "b"], 12), (["--example", "hello"], 13)):
            self.assertEqual(self.cargo("run", *argv)[0], status, argv)

    def test_two_programs_need_a_name_and_the_example_is_not_counted(self):
        code, _, err = self.cargo("run")
        self.assertEqual(code, 1)
        self.assertIn("use --bin NAME; the programs are: a, b", err)
        (self.folder / "src/bin/b.rt").unlink()
        self.assertEqual(self.cargo("run")[0], 0)


@unittest.skipUnless(POSIX, "the stand-in writes shell scripts")
class Test(Targets):
    def test_it_builds_and_runs_the_test_with_no_bazel(self):
        with mock.patch.object(cargo_rattle, "run_bazel", side_effect=AssertionError("Bazel ran")):
            code, out, err = self.cargo("test")
        self.assertEqual(code, 0, out + err)
        self.assertEqual(self.programs_built(), ["test_api"])
        self.assertIn("test tests/api.rt ... ok", out)
        self.assertIn("test result: ok. 1 passed; 0 failed", out)
        self.assertIn("nothing was proved", err)

    def test_it_runs_in_the_folder_of_the_package(self):
        write(self.folder / "tests/data.txt", "x")
        self.scripts(test_api="test -f tests/data.txt")
        code, out, _ = self.run_in(self.folder / "src", "test", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, out)

    def test_a_failure_exits_101_shows_the_output_and_the_others_still_run(self):
        write(self.folder / "tests/zeta.rt", "fn main() {}\n")
        self.scripts(test_api="echo what it said; exit 3")
        code, out, _ = self.cargo("test")
        self.assertEqual(code, 101)
        self.assertIn("test tests/api.rt ... FAILED", out)
        self.assertIn("test tests/zeta.rt ... ok", out)
        self.assertIn("exit status: 3", out)
        self.assertIn("what it said", out)
        self.assertIn("test result: FAILED. 1 passed; 1 failed", out)

    def test_a_panic_is_named(self):
        self.scripts(test_api="kill -ILL $$")
        code, out, _ = self.cargo("test")
        self.assertEqual((code, "the test panicked" in out), (101, True), out)

    def test_a_test_that_does_not_build_exits_101_and_runs_nothing(self):
        self.fake.fail_on = "build"
        code, out, err = self.cargo("test")
        self.assertEqual(code, 101)
        self.assertIn("could not compile `api` (test)", err)
        self.assertNotIn("test result", out)

    def test_a_name_the_filter_and_no_run(self):
        write(self.folder / "tests/zeta.rt", "fn main() {}\n")
        for argv, built in ((["--test", "zeta"], ["test_zeta"]), (["ap"], ["test_api"])):
            self.scripts()
            code, out, err = self.cargo("test", *argv)
            self.assertEqual((code, self.programs_built()), (0, built), out + err)
        self.scripts(test_api="exit 1", test_zeta="exit 1")
        write(self.folder / "src/lib.rt", "pub fn twice(n: u8) -> u8 { n }\n")
        code, out, _ = self.cargo("test", "--no-run")
        self.assertEqual((code, out.count("Executable")), (0, 2), out)
        code, _, err = self.cargo("test", "--test", "nope")
        self.assertEqual((code, "found: api, zeta" in err), (1, True), err)

    def test_a_test_attribute_is_refused_as_nothing_would_run_it(self):
        write(self.folder / "tests/common/mod.rt", "// #[test]\n#[test]\nfn lost() {}\n")
        self.assertEqual(self.cargo("test")[0], 0)  # no test names the module
        write(self.folder / "tests/api.rt", "mod common;\nfn main() {}\n")
        calls = len(self.fake.calls)
        code, _, err = self.cargo("test")
        self.assertEqual(code, 1)
        self.assertIn("common/mod.rt:2 has a `#[test]` function", err)
        self.assertEqual(len(self.fake.calls), calls)

    def test_a_test_attribute_is_refused_wherever_it_stands(self):
        for text, line in (("fn main() {} #[test] fn lost() {}\n", 1),
                           ("fn main() {}\n#[should_panic] #[test]\nfn lost() {}\n", 2),
                           ("fn main() {}\n#[\n    test\n]\nfn lost() {}\n", 2),
                           ("fn main() {}\n/* one */ # /* two */ [test] fn lost() {}\n", 2),
                           ("fn main() {}\nmod tests { #[ignore] #[test] fn lost() {} }\n", 2),
                           ("fn main() { let quote = '\"'; }\n#[inline] #[test] fn lost() {}\n", 2),
                           ("fn main() { let text = r#\"a \" b\"#; } #[test] fn lost() {}\n", 1),
                           ("\ufefffn main() {} #[test] fn lost() {}\n", 1)):
            with self.subTest(text):
                write(self.folder / "tests/api.rt", text)
                code, out, err = self.cargo("test")
                self.assertEqual((code, "api.rt:%d has a `#[test]` function" % line in err), (1, True), out + err)
        self.assertEqual(self.fake.calls, [])

    def test_the_words_in_a_comment_or_a_string_are_no_test_attribute(self):
        for text in ("// fn a() {} #[test]\nfn main() {}\n", "/* a /* b */\n#[test]\n*/\nfn main() {}\n",
                     "/// ```\n/// #[test]\n/// ```\nfn main() {}\n",
                     'fn main() {\n    let a = "\n#[test]\n";\n}\n', 'fn main() {\n    let a = "\\"#[test]";\n}\n',
                     'fn main() {\n    let a = r##"\n"# #[test]\n"##;\n}\n', 'fn main() { let a = br"#[test]"; }\n',
                     "fn main() {}\n#[cfg(test)]\nfn test() {}\n", "fn main() { let a = [test]; }\n"):
            with self.subTest(text):
                write(self.folder / "tests/api.rt", text)
                code, out, err = self.cargo("test")
                self.assertEqual((code, "warning" in err), (0, False), out + err)

    def test_a_test_attribute_is_found_in_every_module_of_the_program(self):
        write(self.folder / "tests/common/lost.rt", "pub fn a() {} #[test] fn lost() {}\n")
        write(self.folder / "tests/common/mod.rt", "pub mod lost;\n")
        for text in ("mod common;\nfn main() {}\n", "#[allow(dead_code)] mod common; fn main() {}\n",
                     "fn main() {}\n#[cfg(test)]\nmod common;\n", "mod common { pub mod lost; }\nfn main() {}\n",
                     "\ufeffmod common;\nfn main() {}\n"):
            with self.subTest(text):
                write(self.folder / "tests/api.rt", text)
                code, out, err = self.cargo("test")
                self.assertEqual((code, "common/lost.rt:1 has a `#[test]` function" in err), (1, True), out + err)
        write(self.folder / "tests/loop.rt", "pub fn a() {} #[test] fn lost() {}\n")
        write(self.folder / "tests/api.rt", "mod r#loop;\nfn main() {}\n")
        code, out, err = self.cargo("test", "--test", "api")
        self.assertEqual((code, "tests/loop.rt:1 has a `#[test]` function" in err), (1, True), out + err)
        (self.folder / "tests/loop.rt").unlink()
        (self.folder / "tests/api.rt").unlink()
        write(self.folder / "tests/lost.rs", "#[test] fn lost() {}\n")
        for text, file in (('#[path = "common/lost.rt"]\nmod other;\nfn main() {}\n', "common/lost.rt"),
                           ("macro_rules! m { () => { mod lost; } }\nm!();\nfn main() {}\n", "tests/lost.rs")):
            write(self.folder / "tests/api.rs", text)
            code, out, err = self.cargo("test", "--test", "api")
            self.assertEqual((code, file + ":1 has a `#[test]` function" in err), (1, True), out + err)

    def test_a_file_that_cannot_be_read_as_rattle_is_named_and_left_to_the_compiler(self):
        for data, line in ((b"fn main() {}\n/* no end\n", 2), (b"fn main() {}\n}\n", 2), (b"fn main() {} // \xff\n", 1)):
            with self.subTest(data):
                (self.folder / "tests/api.rt").write_bytes(data)
                code, out, err = self.cargo("test")
                self.assertEqual(code, 0, out + err)
                self.assertIn("api.rt:%d: a `#[test]` in this file or in its modules may go unnoticed" % line, err)

    def test_a_tests_folder_with_a_build_file_is_bazels(self):
        write(self.folder / "tests/BUILD.bazel")
        code, _, err = self.cargo("test")
        self.assertEqual((code, "no MODULE.bazel" in err), (1, True), err)

    def test_in_a_bazel_module_both_kinds_run_and_a_failed_one_fails_the_command(self):
        write(self.folder / "MODULE.bazel", 'module(name = "tiny")\n')
        verbs = []

        def bazel(args, cwd, capture=False):
            verbs.append(args[0])
            return 0, "//:tiny_test\n" if args[0] == "query" else ""
        with mock.patch.object(cargo_rattle, "run_bazel", bazel):
            code, out, err = self.cargo("test")
            self.assertEqual(code, 0, out + err)
            self.assertEqual(verbs, ["query", "test", "info"])
            self.assertIn("test tests/api.rt ... ok", out)
            self.scripts(test_api="exit 1")
            write(self.folder / "tests/api.rt", "fn main() { }\n")
            self.assertEqual(self.cargo("test")[0], 101)
            del verbs[:]
            self.cargo("test", "--test", "api")
            self.assertEqual(verbs, [])

    def test_a_workspace_runs_the_selected_members_tests(self):
        sample(self.work / "other")
        manifest = json.loads((self.work / "other/Rattle.json").read_text(encoding="utf-8"))
        manifest["name"] = "other"
        write(self.work / "other/Rattle.json", json.dumps(manifest))
        write(self.work / "Rattle.json", json.dumps({"workspace": {"members": ["tiny", "other"]}}))
        for argv, count in (([], 2), (["-p", "other"], 1)):
            code, out, err = self.run_in(self.work, "test", "--compiler", str(self.compiler), *argv)
            self.assertEqual(code, 0, out + err)
            self.assertIn("test result: ok. %d passed" % count, out)


@unittest.skipUnless(REAL and POSIX, "needs $RATTLE_COMPILER, a compiler package for Linux")
class RealCompiler(unittest.TestCase):
    def cargo(self, folder, *argv):
        return subprocess.run([sys.executable, str(SCRIPT), *argv], cwd=folder, capture_output=True,
                              text=True, encoding="utf-8")

    def test_the_sample_package(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = sample(Path(tmp) / "tiny")
            for argv, text in ((["--bin", "a"], "program a\n"), (["--bin", "b"], "program b 6\n"),
                               (["--example", "hello"], "example 8\n")):
                done = self.cargo(folder, "run", *argv)
                self.assertEqual((done.returncode, done.stdout), (0, text), done.stderr)
            done = self.cargo(folder, "test")
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertIn("test tests/api.rt ... ok", done.stdout)
            write(folder / "tests/api.rt", "fn main() {\n    assert!(tiny::twice(21) == 43);\n}\n")
            done = self.cargo(folder, "test")
            self.assertEqual((done.returncode, "the test panicked" in done.stdout), (101, True), done.stdout)
            write(folder / "tests/api.rt", "fn main() {\n    tiny::hidden(1);\n}\n")
            done = self.cargo(folder, "test")  # only what the library makes public
            self.assertEqual(done.returncode, 101)
            self.assertIn("could not compile `api` (test)", done.stderr)
            # a crate that only tests and examples may name
            write(folder / "checks/src/lib.rt", "pub fn even(n: u8) -> bool {\n    n % 2 == 0\n}\n")
            write(folder / "tests/api.rt", "fn main() {\n    assert!(checks::even(tiny::twice(21)));\n}\n")
            manifest = json.loads((folder / "Rattle.json").read_text(encoding="utf-8"))
            manifest["crates"]["tiny"]["test_deps"] = ["checks"]
            manifest["crates"]["checks"] = {"path": "checks", "deps": ["std"]}
            write(folder / "Rattle.json", json.dumps(manifest))
            done = self.cargo(folder, "test")
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)


if __name__ == "__main__":
    unittest.main()
