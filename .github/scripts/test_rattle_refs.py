"""rattle_refs.py names what a build file of Rattle asks for and the tree does not have."""
import unittest

import rattle_refs as r

BASE = {
    "rattle/compiler/lexer/BUILD.bazel": 'rattle_library(\n    name = "lexer",\n    deps = ["//compiler/base", ":tables.bin"],\n)\n'
                                         'theorem_test(\n    name = "lexer_test",\n    crate = ":lexer.tests",\n)\n',
    "rattle/compiler/lexer/tables.bin": "",
    "rattle/compiler/lexer/src/lib.rt": "mod words;\npub(crate) mod marks;\n",
    "rattle/compiler/lexer/src/words.rt": "",
    "rattle/compiler/lexer/src/marks/mod.rt": "mod dots;\n",
    "rattle/compiler/lexer/src/marks/dots.rt": "",
    "rattle/compiler/base/BUILD.bazel": 'rattle_library(name = "base", visibility = ["//visibility:public"])\n',
    "rattle/compiler/base/specs/Lemmas.antt": "pub mod Sums\npub mod Shared\n\nmod _ (n : Nat) where\n",
    "rattle/compiler/base/specs/Lemmas/Shared.antt": "",
    "rattle/compiler/base/lemmas/Sums.antt": "",
    "rattle/logic/contracts/antt-project.json": '{"mounts": {"Core": "../core", "Made": "../../build/mounts/x"}}',
    "rattle/logic/core/Lib.antt": "pub mod Steps\n",
    "rattle/logic/core/Steps.antt": "",
    "rattle/bootstrap/imports": "->../logic/core",
    "rattle/reference/antt-project.json": '{"mounts": {"Logic": "../logic/core"}}',
    "rattle/examples/zip/BUILD.bazel": 'filegroup(name = "zip", srcs = ["//compiler/lexer"])\n',
    "rattle/tests/generated/BUILD.bazel": '[rattle_test(name = "case_" + suffix) for suffix in ("a", "b")]\n'
                                          'filegroup(name = "files", srcs = ["check.sh"])\n',
    "rattle/tests/generated/check.sh": "",
    "rattle/antt/lib": "->../../antt/lib",
    "antt/lib/native/Io.antt": "",
    "x86-model/x86/antt/antt-project.json": '{"mounts": {"native": "../../antt.lib/native"}}',
}


def problems(files=None):
    """The problems of BASE with files changed; a value of None deletes the file."""
    files = {f: t for f, t in (BASE | (files or {})).items() if t is not None}
    links = {f: t[2:] for f, t in files.items() if t.startswith("->")}
    return r.problems(r.Tree(files, links, files.__getitem__))


class Refs(unittest.TestCase):
    def one(self, files, *words):
        found = problems(files=files)
        self.assertEqual(len(found), 1, found)
        for word in words:
            self.assertIn(word, found[0])

    def test_a_tree_with_every_name_passes(self):
        self.assertEqual(problems(), [])

    def test_compiler_a_label_of_a_package_that_is_gone(self):
        self.one({"rattle/compiler/base/BUILD.bazel": None}, "lexer/BUILD.bazel:3", "//compiler/base")

    def test_compiler_a_label_of_a_target_that_is_gone(self):
        self.one({"rattle/compiler/lexer/tables.bin": None}, ":tables.bin")

    def test_compiler_a_module_whose_file_was_renamed(self):
        self.one({"rattle/compiler/lexer/src/words.rt": None, "rattle/compiler/lexer/src/word.rt": ""}, "mod words")

    def test_compiler_a_lemma_module_in_neither_folder(self):
        self.one({"rattle/compiler/base/lemmas/Sums.antt": None}, "mod Sums")

    def test_logic_a_mounted_folder_that_moved(self):
        self.one({"rattle/logic/contracts/antt-project.json": '{"mounts": {"Core": "../cores"}}'}, "contracts", "../cores")

    def test_logic_a_module_whose_file_is_gone(self):
        self.one({"rattle/logic/core/Steps.antt": None}, "mod Steps")

    def test_bootstrap_a_link_to_nothing(self):
        self.one({"rattle/bootstrap/imports": "->../logic/cores"}, "bootstrap/imports", "../logic/cores")

    def test_reference_a_mount_of_nothing(self):
        self.one({"rattle/reference/antt-project.json": '{"mounts": {"Logic": "../logics"}}'}, "reference", "../logics")

    def test_examples_a_label_of_nothing(self):
        self.one({"rattle/examples/zip/BUILD.bazel": 'filegroup(name = "zip", srcs = ["//compiler/lexers"])\n'}, "zip", "lexers")

    def test_antt_a_link_to_nothing(self):
        self.one({"rattle/antt/lib": "->../../antt/libs"}, "rattle/antt/lib")

    def test_x86_model_a_mount_that_antt_does_not_have(self):
        self.one({"x86-model/x86/antt/antt-project.json": '{"mounts": {"native": "../../antt.lib/natives"}}'}, "natives")

    def test_manifests_a_label_in_the_top_build_file(self):
        self.one({"rattle/BUILD.bazel": 'alias(name = "rattle", actual = "//compiler/drivers")\n'}, "rattle/BUILD.bazel:1", "drivers")

    def test_a_package_that_puts_names_together_is_only_looked_up(self):
        self.assertEqual(problems(files={
            "rattle/compiler/base/BUILD.bazel": '[rattle_library(name = "base" + end) for end in ("", "_o3")]\n'}), [])

    def test_a_computed_name_does_not_excuse_an_unrelated_label_in_its_package(self):
        self.one({"rattle/tests/generated/BUILD.bazel":
                  '[rattle_test(name = "case_" + suffix) for suffix in ("a", "b")]\n'
                  'alias(name = "check", actual = ":gone")\n'},
                 "rattle/tests/generated/BUILD.bazel:2", ":gone", "no such target or file")

    def test_a_computed_name_does_not_excuse_a_missing_file_in_its_package(self):
        self.one({"rattle/tests/generated/BUILD.bazel":
                  '[rattle_test(name = "case_" + suffix) for suffix in ("a", "b")]\n'
                  'filegroup(name = "files", srcs = [":gone.sh"])\n'},
                 ":gone.sh", "no such target or file")

    def test_a_target_that_a_computed_name_can_make_is_skipped(self):
        self.assertEqual(problems(files={
            "rattle/tests/generated/BUILD.bazel":
                '[rattle_test(name = "case_" + suffix) for suffix in ("a", "b")]\n'
                'alias(name = "check", actual = ":case_b")\n'}), [])

    def test_only_the_names_the_computed_expression_can_make_are_skipped(self):
        cases = [
            ('[rattle_test(name = mode + "_library") for mode in ("a",)]', ":a_library", ":a_binary"),
            ('[rattle_test(name = "%s_%s_test" % (mode, kind)) for mode in ("a",) for kind in ("b",)]',
             ":a_b_test", ":a_b"),
            ('[rattle_test(name = src.removesuffix(".rt") + "_test") for src in ("a.rt",)]',
             ":a_test", ":a"),
            ('[rattle_test(name = "hosted_" + program) for program in ("a",)]', ":hosted_a", ":a"),
            ('[rattle_test(name = "hosted_" + program + "_" + case) for program in ("a",) for case in ("b",)]',
             ":hosted_a_b", ":hosted_ab"),
            ('[rattle_test(name = f"{mode}_library") for mode in ("a",)]', ":a_library", ":a_binary"),
        ]
        for expr, made, not_made in cases:
            with self.subTest(expr):
                self.assertEqual(problems(files={
                    "rattle/tests/generated/BUILD.bazel":
                        expr + '\nalias(name = "check", actual = "' + made + '")\n'}), [])
                self.one({"rattle/tests/generated/BUILD.bazel":
                          expr + '\nalias(name = "check", actual = "' + not_made + '")\n'},
                         not_made, "no such target or file")

    def test_a_derived_target_of_a_computed_name_is_skipped(self):
        expr = '[rattle_library(name = src.removesuffix(".rt") + "_test") for src in ("a.rt",)]'
        self.assertEqual(problems(files={
            "rattle/tests/generated/BUILD.bazel":
                expr + '\nalias(name = "check", actual = ":a_test_files")\n'
                       'alias(name = "other", actual = ":a_test.tests")\n'}), [])

    def test_a_derived_target_outside_a_computed_pattern_is_refused(self):
        expr = '[rattle_library(name = "hosted_" + program + "_test") for program in ("a",)]'
        self.assertEqual(problems(files={
            "rattle/tests/generated/BUILD.bazel":
                expr + '\nalias(name = "check", actual = ":hosted_a_test_files")\n'}), [])
        self.one({"rattle/tests/generated/BUILD.bazel":
                  expr + '\nalias(name = "check", actual = ":a_test_files")\n'},
                 ":a_test_files", "no such target or file")

    @unittest.skipUnless((r.ROOT / ".git").exists(), "ci_controls.py runs a copy that git does not know")
    def test_the_tree_has_none(self):
        self.assertEqual(r.problems(r.checkout()), [])


if __name__ == "__main__":
    unittest.main()
