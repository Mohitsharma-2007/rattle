# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for the doc tests of `cargo rattle test`: the examples in `///` and `//!` comments.

Three layers. The reading of the source (which fences count, hidden lines, the wrapper, the
name of each test, nested modules) is pure and runs everywhere. The running (`ignore`,
`no_run`, `should_panic`, `compile_fail`, the summary, the exit status) uses a stand-in for
the compiler, a shell script named by `--compiler`, so it needs a POSIX shell. The last layer
runs the real compiler on a real package, and runs only when $RATTLE_COMPILER names a
compiler package (the folder with `rattle` and `std/`, see stack/rattle.sh).

Run: python3 -m unittest discover -s tests -v
"""

import os
import stat
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

from test_cargo_rattle import _cwd, cargo_rattle, no_compiler_around, run_cargo_rattle


def examples(source):
    """[(line, flags, code)] of every Rattle example in a source text."""
    found = []
    for block in cargo_rattle.scan_doc_comments(textwrap.dedent(source))[0]:
        found += cargo_rattle.fenced_examples(block)
    return found


class Fences(unittest.TestCase):
    def test_a_bare_fence_and_rust_and_rattle_are_examples(self):
        for info in ("", "rust", "rattle", "rust,edition2021", "{.rust}"):
            self.assertEqual(cargo_rattle.fence_flags(info), set(), info)

    def test_other_languages_are_not_examples(self):
        for info in ("text", "console", "antt", "python", "rust,notrust", "sh"):
            self.assertIsNone(cargo_rattle.fence_flags(info), info)

    def test_the_attributes_are_read_in_any_order_and_with_commas_or_spaces(self):
        self.assertEqual(cargo_rattle.fence_flags("should_panic,no_run"),
                         {"should_panic", "no_run"})
        self.assertEqual(cargo_rattle.fence_flags("rust compile_fail"), {"compile_fail"})
        self.assertEqual(cargo_rattle.fence_flags("ignore-windows"), {"ignore"})

    def test_only_fenced_code_is_an_example_and_its_line_is_the_fence(self):
        found = examples('''\
            /// Text.
            ///
            /// ```
            /// let a = 1;
            /// ```
            ///
            /// ```text
            /// not code
            /// ```
            ///
            /// ~~~rust,ignore
            /// let b = 2;
            /// ~~~
            pub fn f() {}
            ''')
        self.assertEqual([(line, flags) for line, flags, _ in found],
                         [(3, set()), (11, {"ignore"})])
        self.assertEqual(found[0][2], "let a = 1;\n")

    def test_a_longer_fence_holds_a_shorter_one(self):
        found = examples('''\
            /// ````
            /// ```
            /// still the example
            /// ````
            fn f() {}
            ''')
        self.assertEqual(found[0][2], "```\nstill the example\n")

    def test_hidden_lines_stay_in_the_code_and_two_hashes_make_one(self):
        found = examples('''\
            /// ```
            /// # let hidden = 1;
            /// #
            /// ## not hidden
            /// let shown = hidden;
            /// #[allow(unused)]
            /// ```
            fn f() {}
            ''')
        self.assertEqual(found[0][2], "let hidden = 1;\n\n# not hidden\nlet shown = hidden;\n"
                                      "#[allow(unused)]\n")

    def test_the_indent_that_all_lines_share_is_taken_away(self):
        found = examples('''\
            ///    ```
            ///    if true {
            ///        f();
            ///    }
            ///    ```
            fn f() {}
            ''')
        self.assertEqual(found[0][2], "if true {\n    f();\n}\n")


class LongComments(unittest.TestCase):
    """`/** */` and `/*! */`, which rustdoc reads as it reads `///` and `//!`."""

    def test_the_example_is_read_without_the_column_of_stars(self):
        found = examples('''\
            /** Text.
             *
             * ```
             * if true {
             *     f();
             * }
             * ```
             */
            fn f() {}
            ''')
        self.assertEqual(found, [(3, set(), "if true {\n    f();\n}\n")])

    def test_no_stars_are_needed(self):
        found = examples('''\
            /**
                ```no_run
                let a = 2
                    * 3;
                ```
            */
            fn f() {}
            ''')
        self.assertEqual(found, [(2, {"no_run"}, "let a = 2\n    * 3;\n")])

    def test_it_ends_at_its_own_end_and_code_may_follow(self):
        found = examples('''\
            /**
            ```
            let a = /* one */ 1;
            ```
            */ fn f() {}
            /// ```
            /// let b = 2;
            /// ```
            fn g() {}
            ''')
        self.assertEqual([(line, code) for line, _, code in found],
                         [(2, "let a = /* one */ 1;\n"), (6, "let b = 2;\n")])

    def test_it_is_named_by_its_item_and_an_inner_one_by_its_module(self):
        blocks, _ = cargo_rattle.scan_doc_comments(textwrap.dedent('''\
            pub mod inner {
                /*! The module. */
                /** One. */
                pub fn one() {}
                /** Two. */ pub fn two() {}
            }
            fn last() {} /// not reached
            '''))
        self.assertEqual([(b.line, b.path, b.lines) for b in blocks], [
            (2, ("inner",), ["The module. "]), (3, ("inner", "one"), ["One. "]),
            (5, ("inner", "two"), ["Two. "])])

    def test_other_comments_are_not_docs(self):
        for text in ("/* ```\nx\n``` */\n", "/***\n```\nx\n```\n*/\n", "/**/\n// ```\n"):
            self.assertEqual(examples(text + "fn f() {}\n"), [], text)
        found = examples("/**/\n/// ```\n/// let a = 1;\n/// ```\nfn f() {}\n")
        self.assertEqual([line for line, _, _ in found], [2])


class Wrapper(unittest.TestCase):
    def test_a_body_goes_into_main(self):
        self.assertEqual(cargo_rattle.wrap_example("let a = 1;\n"), "fn main() {\nlet a = 1;\n}\n")

    def test_a_program_with_main_is_kept(self):
        code = "fn main() {\n    let a = 1;\n}\n"
        self.assertEqual(cargo_rattle.wrap_example(code), code)

    def test_inner_attributes_and_extern_crate_go_above_main(self):
        wrapped = cargo_rattle.wrap_example("#![allow(unused)]\nextern crate x;\nlet a = 1;\n")
        self.assertEqual(wrapped, "#![allow(unused)]\nextern crate x;\nfn main() {\nlet a = 1;\n}\n")


    def test_an_example_that_ends_with_a_result_may_use_a_question_mark(self):
        for end in ("Ok::<(), String>(())\n", "Ok::<(), String>(()) \n\n"):
            wrapped = cargo_rattle.wrap_example("#![allow(unused)]\nf()?;\n" + end)
            self.assertEqual(wrapped, "#![allow(unused)]\nfn main() {\n"
                             "fn _inner() -> core::result::Result<(), impl std::fmt::Debug> {\n"
                             "f()?;\n" + end + "}\n_inner().unwrap()\n}\n")

    def test_a_unit_result_in_the_middle_changes_nothing(self):
        code = "assert_eq!(f(), Ok(()));\nlet a = Some(());\n"
        self.assertEqual(cargo_rattle.wrap_example(code), "fn main() {\n" + code + "}\n")


class Names(unittest.TestCase):
    def blocks(self, source):
        blocks, modules = cargo_rattle.scan_doc_comments(textwrap.dedent(source))
        return [(b.line, b.path) for b in blocks], modules

    def test_an_item_is_named_by_its_path(self):
        blocks, _ = self.blocks('''\
            //! The crate.
            /// A function.
            #[inline]
            pub fn add() {}
            /// A struct.
            pub struct Pair { /** x */ pub x: u32 }
            pub mod inner {
                //! The module.
                /// Deep.
                pub const fn twice() {}
                /// An impl.
                impl Pair {
                    /// A method.
                    pub fn new() {}
                }
                impl<T: Into<u8>> Trait for Wrapper<T> where T: Copy {
                    /// A method of a trait impl.
                    fn go() {}
                }
            }
            /// After the block.
            fn last() {}
            ''')
        self.assertEqual(blocks, [
            (1, ()), (2, ("add",)), (5, ("Pair",)), (8, ("inner",)), (9, ("inner", "twice")),
            (11, ("inner", "Pair")), (13, ("inner", "Pair", "new")),
            (17, ("inner", "Wrapper", "go")), (21, ("last",))])

    def test_braces_in_strings_and_comments_do_not_move_the_path(self):
        blocks, _ = self.blocks('''\
            pub mod a {
                fn f() { let s = "}"; let c = '}'; /* } */ } // }
                /// Still in a.
                fn g() {}
            }
            ''')
        self.assertEqual(blocks, [(3, ("a", "g"))])

    def test_a_module_declared_in_a_file_is_found(self):
        _, modules = self.blocks('''\
            mod one;
            pub mod two;
            mod inline {
                mod three;
            }
            ''')
        self.assertEqual(modules, [((), "one"), ((), "two"), (("inline",), "three")])

    def test_a_raw_name_is_read_without_its_mark(self):
        blocks, modules = self.blocks('''\
            mod r#match;
            pub(crate) mod r#plain ;
            mod r#loop {
                mod r#in;
                /// Deep.
                pub fn r#move() {}
            }
            ''')
        self.assertEqual(modules, [((), "match"), ((), "plain"), (("loop",), "in")])
        self.assertEqual(blocks, [(5, ("loop", "move"))])

    def test_a_test_is_named_like_rustdoc_names_it(self):
        test = cargo_rattle.DocTest("c", "src/lib.rt", 5, ("inner", "twice"), set(), "")
        self.assertEqual(test.name, "src/lib.rt - inner::twice (line 5)")
        test = cargo_rattle.DocTest("c", "src/lib.rt", 1, (), set(), "")
        self.assertEqual(test.name, "src/lib.rt - (line 1)")


def write(folder, files):
    for name, text in files.items():
        path = Path(folder) / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(textwrap.dedent(text), encoding="utf-8")


MANIFEST = '{"name": "tiny", "version": "0.1.0", "crates": {"tiny": {"path": ".", "deps": ["std"]}}}'


class Collect(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.package = Path(self._dir.name).resolve() / "tiny"

    def test_examples_in_a_nested_module_file_are_found_with_their_path(self):
        write(self.package, {"Rattle.json": MANIFEST,
                             "src/lib.rt": "//! ```\n//! let a = 1;\n//! ```\npub mod outer;\n",
                             "src/outer.rt": "pub mod deep;\n/// ```\n/// let b = 2;\n/// ```\npub fn f() {}\n",
                             "src/outer/deep.rt": "/// ```\n/// let c = 3;\n/// ```\npub fn g() {}\n"})
        names = [t.name for t in cargo_rattle.collect_doc_tests(self.package)["tiny"]]
        self.assertEqual(names, ["src/lib.rt - (line 1)", "src/outer.rt - outer::f (line 2)",
                                 "src/outer/deep.rt - outer::deep::g (line 1)"])

    def test_examples_in_a_module_with_a_raw_name_are_found(self):
        example = "/// ```\n/// let a = 1;\n/// ```\npub fn f() {}\n"
        write(self.package, {"Rattle.json": MANIFEST, "src/lib.rt": "pub mod r#loop;\npub mod r#plain;\n",
                             "src/loop.rt": "pub mod r#in;\n" + example, "src/loop/in.rt": example,
                             "src/plain/mod.rt": example})
        names = [t.name for t in cargo_rattle.collect_doc_tests(self.package)["tiny"]]
        self.assertEqual(names, ["src/loop.rt - loop::f (line 2)", "src/loop/in.rt - loop::in::f (line 1)",
                                 "src/plain/mod.rt - plain::f (line 1)"])

    def test_a_package_without_examples_has_no_tests(self):
        write(self.package, {"Rattle.json": MANIFEST,
                             "src/lib.rt": "/// No example here.\n/// ```text\n/// x\n/// ```\npub fn f() {}\n"})
        self.assertEqual(cargo_rattle.collect_doc_tests(self.package), {"tiny": []})

    def test_a_crate_without_a_library_root_is_left_out(self):
        write(self.package, {"Rattle.json": MANIFEST, "src/main.rt": "/// ```\n/// 1\n/// ```\nfn main() {}\n"})
        self.assertEqual(cargo_rattle.collect_doc_tests(self.package), {})

    def test_a_broken_manifest_is_named(self):
        (self.package / "tests").mkdir(parents=True)
        for text, words in (("{", "Rattle.json is not valid JSON"), ("[1]", "Rattle.json is not a JSON object")):
            write(self.package, {"Rattle.json": text})
            for argv in (["test"], ["test", "--doc"]):
                with self.subTest(text=text, argv=argv), _cwd(self.package):
                    code, _, err = run_cargo_rattle(*argv)
                    self.assertEqual(code, 1)
                    self.assertIn(words, err)


# The stand-in for `rattle build ... --output OUT ... app=EXAMPLE,...`. The example's text says
# what happens: `COMPILE_ERROR` fails the build, `PANIC` makes a program that ends with the status
# of a panic (132), `FAIL` one that ends with 1, `HANG` one that never ends. It records what it
# built in $FAKE_LOG.
FAKE_COMPILER = """#!/bin/sh
[ "$1" = build ] || exit 2
all="$*"; out=""; example=""
while [ $# -gt 0 ]; do
  case "$1" in
    --output) out="$2"; shift ;;
    app=*) example="${1#app=}"; example="${example%%,*}" ;;
  esac
  shift
done
echo "build $example" >> "$FAKE_LOG"
echo "$all" >> "$FAKE_LOG.args"
cat "$example" >> "$FAKE_LOG.src"
if grep -q COMPILE_ERROR "$example"; then echo "error: the stand-in refuses this"; exit 1; fi
status=0
grep -q PANIC "$example" && status=132
grep -q FAIL "$example" && status=1
printf '#!/bin/sh\\necho "run %s" >> "$FAKE_LOG"\\necho "output of the example"\\nexit %s\\n' "$example" "$status" > "$out"
chmod +x "$out"
"""


@unittest.skipIf(sys.platform == "win32", "the stand-in for the compiler is a shell script")
class Running(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        base = Path(self._dir.name).resolve()
        self.package = base / "tiny"
        self.compiler = base / "compiler"
        (self.compiler / "std").mkdir(parents=True)
        for lib in ("core", "alloc", "std"):
            (self.compiler / "std" / (lib + ".rti")).write_text("")
        rattle = self.compiler / "rattle"
        rattle.write_text(FAKE_COMPILER)
        rattle.chmod(rattle.stat().st_mode | stat.S_IXUSR)
        self.log = base / "log"
        self.log.write_text("")
        os.environ["FAKE_LOG"] = str(self.log)
        self.addCleanup(os.environ.pop, "FAKE_LOG", None)

    def lib(self, *examples):
        """A package whose docs hold these examples: (fence info, code) each."""
        text = "".join("/// ```%s\n/// %s\n/// ```\npub fn f%d() {}\n" % (info, code, i)
                       for i, (info, code) in enumerate(examples))
        write(self.package, {"Rattle.json": MANIFEST, "src/lib.rt": text})

    def run_doc(self, *argv):
        with _cwd(self.package):
            return run_cargo_rattle("test", "--doc", "--compiler", str(self.compiler), *argv)

    def calls(self):
        return self.log.read_text().splitlines()

    def test_an_example_is_built_and_run_and_reported(self):
        self.lib(("", "assert!(true);"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 0, out)
        self.assertIn("   Doc-tests tiny", out)
        self.assertIn("running 1 doc test\n", out)
        self.assertIn("test src/lib.rt - f0 (line 1) ... ok", out)
        self.assertIn("test result: ok. 1 passed; 0 failed; 0 ignored; 0 filtered out", out)
        self.assertEqual([c.split()[0] for c in self.calls()], ["build", "run"])

    def test_the_example_is_wrapped_in_main(self):
        self.lib(("", "let x = 1;"))
        self.run_doc()
        self.assertEqual(Path(str(self.log) + ".src").read_text(), "fn main() {\nlet x = 1;\n}\n")

    def test_a_failing_example_is_reported_with_its_output_and_exits_101(self):
        self.lib(("", "FAIL"), ("", "assert!(true);"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 101)
        self.assertIn("test src/lib.rt - f0 (line 1) ... FAILED", out)
        self.assertIn("test src/lib.rt - f1 (line 5) ... ok", out)
        self.assertIn("---- src/lib.rt - f0 (line 1) stdout ----", out)
        self.assertIn("output of the example", out)
        self.assertIn("test result: FAILED. 1 passed; 1 failed; 0 ignored", out)

    def test_an_example_that_does_not_compile_fails_with_the_compiler_output(self):
        self.lib(("", "COMPILE_ERROR"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 101)
        self.assertIn("the example did not compile", out)
        self.assertIn("error: the stand-in refuses this", out)

    def test_ignore_builds_nothing(self):
        self.lib(("ignore", "COMPILE_ERROR"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 0, out)
        self.assertIn("src/lib.rt - f0 (line 1) ... ignored", out)
        self.assertIn("0 passed; 0 failed; 1 ignored", out)
        self.assertEqual(self.calls(), [])

    def test_no_run_builds_and_never_runs(self):
        self.lib(("no_run", "FAIL"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 0, out)
        self.assertEqual([c.split()[0] for c in self.calls()], ["build"])

    def test_a_cycle_between_crates_is_refused_before_building(self):
        write(self.package, {
            "Rattle.json": '{"name": "tiny", "version": "0.1.0", "crates": {"a": {"path": ".", "deps": ["b"]}, "b": {"path": ".", "deps": ["a"]}}}',
            "src/lib.rt": "/// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n"})
        code, out, err = self.run_doc("--no-run")
        self.assertEqual(code, 1, out + err)
        self.assertEqual(out, "")
        self.assertIn("the crates need each other in a circle: a -> b -> a", err)
        self.assertNotIn("Traceback", err)
        self.assertEqual(self.calls(), [])
        self.assertFalse((self.package / "target").exists())

    def test_no_run_still_fails_when_the_example_does_not_compile(self):
        self.lib(("no_run", "COMPILE_ERROR"))
        self.assertEqual(self.run_doc()[0], 101)

    def test_the_no_run_option_builds_every_example_and_runs_none(self):
        self.lib(("", "FAIL"), ("should_panic", "PANIC"), ("no_run", "HANG"), ("compile_fail", "COMPILE_ERROR"),
                 ("ignore", "COMPILE_ERROR"))
        code, out, err = self.run_doc("--no-run")
        self.assertEqual(code, 0, out + err)
        self.assertEqual([c.split()[0] for c in self.calls()], ["build"] * 4)
        self.assertIn("building, not running, 5 doc tests\n", out)
        for name, verdict in (("f0 (line 1)", "built"), ("f1 (line 5)", "built"), ("f2 (line 9)", "built"),
                              ("f3 (line 13)", "ok"), ("f4 (line 17)", "ignored")):
            self.assertIn("test src/lib.rt - %s ... %s\n" % (name, verdict), out)
        self.assertIn("build result: ok. 3 built and not run; 1 refused by the compiler, as marked; "
                      "0 failed; 1 ignored; 0 filtered out", out)
        self.assertNotIn("passed", out)

    def test_the_no_run_option_still_fails_for_what_the_build_shows(self):
        self.lib(("", "COMPILE_ERROR"), ("compile_fail", "fine"), ("", "fine"))
        code, out, _ = self.run_doc("--no-run")
        self.assertEqual(code, 101)
        self.assertIn("error: the stand-in refuses this", out)
        self.assertIn("marked `compile_fail`, and it compiled", out)
        self.assertIn("build result: FAILED. 1 built and not run; 0 refused by the compiler, as marked; 2 failed", out)
        self.assertNotIn("run", [c.split()[0] for c in self.calls()])

    def test_the_no_run_option_with_no_compiler_is_refused(self):
        self.lib(("", "assert!(true);"))
        with _cwd(self.package), no_compiler_around():
            code, _, err = run_cargo_rattle("test", "--doc", "--no-run")
        self.assertEqual(code, 1)
        self.assertIn("no Rattle compiler found to build 1 doc test", err)

    def test_should_panic_passes_on_a_panic_and_fails_on_anything_else(self):
        self.lib(("should_panic", "PANIC"), ("should_panic", "FAIL"), ("should_panic", "ok"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 101)
        self.assertIn("f0 (line 1) ... ok", out)
        self.assertIn("f1 (line 5) ... FAILED", out)
        self.assertIn("f2 (line 9) ... FAILED", out)
        self.assertIn("did not panic as expected (status 1)", out)

    def test_a_panic_fails_an_ordinary_example(self):
        self.lib(("", "PANIC"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 101)
        self.assertIn("the example panicked (status 132)", out)

    def test_compile_fail_needs_a_build_that_fails_and_never_runs(self):
        self.lib(("compile_fail", "COMPILE_ERROR"), ("compile_fail", "fine"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 101)
        self.assertIn("f0 (line 1) ... ok", out)
        self.assertIn("f1 (line 5) ... FAILED", out)
        self.assertIn("marked `compile_fail`, and it compiled", out)
        self.assertNotIn("run", [c.split()[0] for c in self.calls()])

    def test_a_filter_keeps_the_tests_whose_name_has_it(self):
        self.lib(("", "assert!(true);"), ("", "assert!(true);"))
        code, out, _ = self.run_doc("f1")
        self.assertEqual(code, 0, out)
        self.assertIn("running 1 doc test", out)
        self.assertNotIn("f0", out)
        self.assertIn("1 passed; 0 failed; 0 ignored; 1 filtered out", out)

    def test_a_package_with_no_examples_says_so_and_needs_no_compiler(self):
        write(self.package, {"Rattle.json": MANIFEST, "src/lib.rt": "/// Plain.\npub fn f() {}\n"})
        with _cwd(self.package):
            code, out, _ = run_cargo_rattle("test", "--doc")
        self.assertEqual(code, 0)
        self.assertIn("no doc tests in", out)
        self.assertNotIn("Doc-tests", out)

    def test_examples_without_a_compiler_are_refused_and_nothing_is_said_to_pass(self):
        self.lib(("", "assert!(true);"))
        with _cwd(self.package), no_compiler_around():
            code, out, err = run_cargo_rattle("test", "--doc")
        self.assertEqual(code, 1)
        self.assertIn("no Rattle compiler found to run 1 doc test (--no-doc leaves them out):", err)
        self.assertNotIn("passed", out)

    def test_examples_that_are_all_ignored_need_no_compiler(self):
        self.lib(("ignore", "assert!(true);"))
        with _cwd(self.package), no_compiler_around():
            code, out, err = run_cargo_rattle("test", "--doc")
        self.assertEqual(code, 0, err)
        self.assertIn("0 passed; 0 failed; 1 ignored", out)

    def test_a_folder_that_is_not_a_compiler_is_refused(self):
        self.lib(("", "assert!(true);"))
        with _cwd(self.package):
            code, _, err = run_cargo_rattle("test", "--doc", "--compiler", str(self.package))
        self.assertEqual(code, 1)
        self.assertIn("has no `rattle` and no `std/std.rti`", err)

    def test_outside_a_package_it_refuses(self):
        with tempfile.TemporaryDirectory() as bare:
            with _cwd(Path(bare).resolve()):
                code, _, err = run_cargo_rattle("test", "--doc")
        self.assertEqual(code, 1)
        self.assertIn("no Rattle.json", err)

    def test_a_crate_that_needs_a_crate_from_elsewhere_is_refused(self):
        write(self.package, {"Rattle.json": '{"name": "tiny", "version": "0.1.0", "crates": '
                             '{"tiny": {"path": ".", "deps": ["std", "ascii"]}}}',
                             "src/lib.rt": "/// ```\n/// 1\n/// ```\nfn f() {}\n"})
        code, _, err = self.run_doc()
        self.assertEqual(code, 1)
        self.assertIn("depends on ascii", err)

    def test_the_other_crates_of_the_package_are_built_first(self):
        write(self.package, {
            "Rattle.json": '{"name": "tiny", "version": "0.1.0", "crates": {'
                           '"tiny": {"path": "tiny", "deps": ["std", "tiny_base"]},'
                           '"tiny_base": {"path": "base", "deps": ["std"]}}}',
            "tiny/src/lib.rt": "/// ```\n/// 1\n/// ```\nfn f() {}\n",
            "base/src/lib.rt": "/// ```\n/// 2\n/// ```\nfn g() {}\n"})
        code, out, _ = self.run_doc()
        self.assertEqual(code, 0, out)
        self.assertIn("   Doc-tests tiny\n", out)
        self.assertIn("   Doc-tests tiny_base\n", out)
        args = Path(str(self.log) + ".args").read_text().splitlines()
        first = [a for a in args if "tiny/src/lib.rt" in a][0]
        self.assertLess(first.index("tiny_base=%s" % (self.package / "base" / "src" / "lib.rt")),
                        first.index("tiny=%s" % (self.package / "tiny" / "src" / "lib.rt")))
        self.assertIn("app=", first)
        self.assertRegex(first, r"app=\S+example\d+\.rt,core,std,tiny,tiny_base")


class AfterTheTargets(unittest.TestCase):
    """The doc tests come after the Bazel tests, as in `cargo test`, and only if those passed."""

    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.root = Path(self._dir.name).resolve() / "tiny"
        write(self.root, {"MODULE.bazel": 'module(name = "tiny")\n', "Rattle.json": MANIFEST,
                          "src/lib.rt": "/// ```\n/// 1\n/// ```\nfn f() {}\n"})
        self._run_bazel = cargo_rattle.run_bazel
        self.addCleanup(setattr, cargo_rattle, "run_bazel", self._run_bazel)
        self.bazel_status = 0

        def fake(args, cwd, capture=False):
            if args[0] == "query":
                return 0, "//:t\n"
            if args[0] == "info":
                return 0, str(Path(self._dir.name) / "logs") + "\n"
            return self.bazel_status, ""
        cargo_rattle.run_bazel = fake
        log = Path(self._dir.name) / "logs" / "t" / "test.log"
        log.parent.mkdir(parents=True)
        log.write_text("1 passed, 0 failed\n")

    def test_without_a_compiler_the_run_is_refused_and_no_doc_leaves_them_out(self):
        with _cwd(self.root), no_compiler_around():
            code, out, err = run_cargo_rattle("test")
            self.assertEqual(code, 1)
            self.assertIn("no Rattle compiler found to run 1 doc test", err)
            code, out, _ = run_cargo_rattle("test", "--no-doc")
        self.assertEqual(code, 0, out)
        self.assertNotIn("Doc-tests", out)

    def test_a_failed_target_stops_before_the_doc_tests(self):
        self.bazel_status = 3
        with _cwd(self.root):
            code, out, _ = run_cargo_rattle("test")
        self.assertEqual(code, 101)
        self.assertNotIn("Doc-tests", out)


REAL = os.environ.get("RATTLE_COMPILER")


@unittest.skipUnless(REAL and sys.platform != "win32",
                     "set RATTLE_COMPILER to a compiler package (rattle and std/) to run these")
class WithTheRealCompiler(unittest.TestCase):
    """Real builds and runs: every example is compiled by `rattle` and its program is run."""

    LIB = textwrap.dedent('''\
        //! The crate.
        //!
        //! ```
        //! assert_eq!(tiny::add(1, 2), 3);
        //! ```

        /// Adds.
        ///
        /// ```
        /// use tiny::add;
        /// # let hidden = 40;
        /// assert_eq!(add(hidden, 2), 42);
        /// ```
        ///
        /// ```should_panic
        /// assert_eq!(tiny::add(1, 1), 3);
        /// ```
        ///
        /// ```no_run
        /// loop {}
        /// ```
        ///
        /// ```ignore
        /// this is not even Rattle
        /// ```
        ///
        /// ```compile_fail
        /// let x: u32 = "text";
        /// ```
        ///
        /// ```text
        /// not code
        /// ```
        pub fn add(a: u32, b: u32) -> u32 {
            a + b
        }

        pub mod inner {
            /// ```
            /// assert_eq!(tiny::inner::twice(2), 4);
            /// ```
            pub fn twice(a: u32) -> u32 {
                a * 2
            }
        }

        /** Half of an even number.
         *
         * ```
         * let half = tiny::half(8)?;
         * assert_eq!(half, 4);
         * # Ok::<(), String>(())
         * ```
         *
         * ```should_panic
         * tiny::half(3)?;
         * Ok::<(), String>(())
         * ```
         */
        pub fn half(a: u32) -> Result<u32, String> {
            if a % 2 == 0 { Ok(a / 2) } else { Err(String::from("odd")) }
        }
        ''')

    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.package = Path(self._dir.name).resolve() / "tiny"
        write(self.package, {"Rattle.json": MANIFEST})
        (self.package / "src").mkdir()
        (self.package / "src" / "lib.rt").write_text(self.LIB)

    def run_doc(self):
        with _cwd(self.package):
            return run_cargo_rattle("test", "--doc", "--compiler", REAL, "-j", "4")

    def test_each_example_is_built_and_run(self):
        code, out, err = self.run_doc()
        self.assertEqual(code, 0, out + err)
        self.assertIn("src/lib.rt - (line 3) ... ok", out)
        self.assertIn("src/lib.rt - add (line 9) ... ok", out)
        self.assertIn("src/lib.rt - add (line 15) ... ok", out)
        self.assertIn("src/lib.rt - add (line 19) ... ok", out)
        self.assertIn("src/lib.rt - add (line 23) ... ignored", out)
        self.assertIn("src/lib.rt - add (line 27) ... ok", out)
        self.assertIn("src/lib.rt - inner::twice (line 39) ... ok", out)
        self.assertIn("src/lib.rt - half (line 49) ... ok", out)
        self.assertIn("src/lib.rt - half (line 55) ... ok", out)
        self.assertIn("test result: ok. 8 passed; 0 failed; 1 ignored; 0 filtered out", out)

    def test_a_wrong_example_fails_and_exits_101(self):
        (self.package / "src" / "lib.rt").write_text(
            self.LIB.replace("assert_eq!(tiny::inner::twice(2), 4);",
                             "assert_eq!(tiny::inner::twice(2), 5);"))
        code, out, _ = self.run_doc()
        self.assertEqual(code, 101)
        self.assertIn("src/lib.rt - inner::twice (line 39) ... FAILED", out)
        self.assertIn("test result: FAILED. 7 passed; 1 failed; 1 ignored", out)


if __name__ == "__main__":
    unittest.main()
