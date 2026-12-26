# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for "cargo rattle coverage": where the marks go, what the report says, and the whole command.

The first two layers read text only. The third runs the command with the stand-in compiler of
test_build.py, whose program writes the numbers that marks would write. The last builds and runs a
marked program with the real compiler, and runs only when $RATTLE_COMPILER names a compiler package.

Run: python3 -m unittest discover -s tests -v
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from test_build import POSIX, Base, write
from test_cargo_rattle import SCRIPT, cargo_rattle, make_package
from test_workspace_build import InWorkspace


PATH = os.environ.get("PATH", "")


def places(text, rust=False):
    """The text with a "@" where each mark goes, and "‹" and "›" where one gets its own braces."""
    added = []
    for offset, _, end in cargo_rattle._Marks(text, rust).places:
        added.append((offset, 1, "@" if end is None else "‹@"))
        if end is not None:
            added.append((end, 0, "›"))
    out, last = "", 0
    for offset, _, mark in sorted(added):
        out, last = out + text[last:offset] + mark, offset
    return out + text[last:]


class Places(unittest.TestCase):
    def check(self, marked, rust=False):
        self.assertEqual(places(re.sub("[‹@›]", "", marked), rust), marked)

    def test_each_statement_and_the_value_at_the_end_get_a_mark(self):
        self.check("fn f(x: u8) -> u8 { @let y = x; @g(y); @y + 1 }")
        self.check("fn f() {}\nfn g() { ; @a(); ; }")

    def test_the_blocks_of_an_if_a_loop_and_the_others(self):
        self.check("fn f() { @if a { @b() } else if c == d { @e() } else { @g(); } @h() }")
        self.check("fn f() { @while a < b { @c(); } @for x in 0..n { @d(x) } @'a: loop { @break 'a; } }")
        self.check("fn f() { @unsafe { @a() } @{ @b() } @do { @c() } finally { @d() } @e() }")
        self.check("fn f() { @let Some(x) = y else { @return; }; @while let Some(z) = q.pop() { @z(); } }")

    def test_a_statement_ends_at_the_brace_unless_a_dot_or_a_question_mark_follows(self):
        self.check("fn f() { @if a { @b } else { @c }.d(); @match e { _ => { @g } }?; @h() }")
        self.check("fn f() { @vec! { a; b } @c!{ d; e }.g(); @h(); }")

    def test_a_match_arm_without_braces_gets_a_pair_and_a_mark(self):
        self.check("fn f() { @match a { B { c, .. } if c < 3 => ‹@d›, E | G => { @h(); } _ => ‹@match i { _ => ‹@j ›}›, } }")
        self.check("fn f() { @match a { b => {} c => ‹@if d { @e() } ›g => ‹@return›, h => ‹@i = 3›, j => ‹@k!{ l } ›_ => ‹@()›} }")
        self.check("fn f() { @match a { b => { @c }.d(), e => unsafe { @f() }, g => ‹@const { 3 }›, h => ‹@#[i] j›} }")
        self.check("fn f() { @match a { #[cfg(test)] b => c, d => ‹@e ›} }")

    def test_the_braces_of_nested_values_close_in_order(self):
        text = "fn f() { match a { b => |c| d, e => g // h\n } }"
        ran = "crate::rattle_coverage_marks::ran(%d); "
        self.assertEqual(cargo_rattle.marked_text(text, cargo_rattle._Marks(text).places, 0),
                         ("fn f() { " + ran + "match a { b => { " + ran + "|c| { " + ran + "d}}, e => { " + ran
                          + "g // h\n }} }") % (0, 1, 2, 3))

    def test_a_struct_is_no_block_but_the_blocks_in_it_are(self):
        self.check("fn f() { @let s = S { a, b: { @c() }, ..d }; @if x == (S { a: 1 }) { @g(); } }")
        self.check("fn f() -> S { @a::S::<{ 3 }> { b } }")

    def test_a_condition_ends_at_its_body(self):
        self.check("fn f() { @if match a { _ => ‹@true ›} { @b(); } @if { @c } { @d(); } @if a && b[1] { @e(); } }")

    def test_closures(self):
        self.check("fn f() { @a(|x| { @b(x) }, || { @c(); }, move |(d, e): (u8, u8)| ‹@d | e›); @g() }")
        self.check("fn f() { @let h = |x: u8| -> u8 ensures { result ≡ x } { @x }; @h(1) }")
        self.check("fn f() { @a || b; @c(#[inline] |x| { @x }) }")
        self.check("fn f() { @let g = |x| ‹@x + 1›; @h(|| ‹@|y: u8| ‹@y = 2››, [|z| ‹@S { z, a: 1 }›; 3]) }")
        self.check("fn f() { @a.b(|x| ‹@match x { c => ‹@d›, }.e()›).g(|(h, i)| ‹@h < i›) }")
        self.check("fn f() { @if a.any(|x| ‹@x == S { b: 1 }›) { @c() } }")
        self.check("fn f() -> G { @|x| ‹@x ›}")

    def test_the_contract_of_a_closure_is_no_code(self):
        self.check("fn f() { @a(|| total_if { ⊤ } { @b() }, move |x| always io { x } ensures { -- }\n x } { @c() }) }")
        self.check("fn f() { @a(|x| panics_only_if * g { h' } { @x }, |spec| ‹@spec›, |y| ‹@always + y›) }")

    def test_shifts_comparisons_and_generics(self):
        self.check("fn f() { @a << 3; @b < c; @let v: Vec<Vec<u8>> = <T as D>::e(); @g::<Vec<u8>>(1 << (2 >> 1)) }")
        self.check("fn f() { @x as for<'a> fn(&'a u8); @[0; { 3 }]; @[a(), { @b() }]; }")

    def test_a_contract_is_no_code(self):
        self.check("fn f(x: [u8; 3]) -> [u8; 3]\n    requires { x < { 1 } -- } a quote \" and a brace {\n }\n"
                   "    ensures * same { result ≡ x.old' }\n    panics_only_if { ⊥ {- } -} }\n"
                   "    ghost n: { Nat }\n{ @x }")
        self.check('fn f() for "C" { a "}" b\'}\' } always io { x } { @a() }')

    def test_proof_statements_and_ghost_items_get_none(self):
        self.check("ghost { from A.B use c' };\nfn f() { prove! { it's -- }\n }; @a(); ghost n : { Nat } = { 0 }; @b() }")

    def test_the_words_of_contracts_are_names_elsewhere(self):
        self.check("fn spec(always: bool) { @if always { @a(); } @match spec { _ => {} } }")

    def test_items_are_read_and_their_functions_marked(self):
        self.check("impl<T: A<{ 3 }>> B for C<T> { const D: u8 = { 1 }; fn e(&self) { @g() } }\n"
                   "trait H { fn i(); fn j() { @k() } }\nmod l { pub(crate) fn m() { @n() } }\n"
                   "struct O<T>(T);\nenum P { Q = { 1 } }\nextern \"C\" { fn r(); }\n"
                   "pub unsafe extern \"C\" fn s() { @t() }\nstatic U: fn() = || { v() };\n")
        self.check("fn f() { fn g() { @h() } const I: u8 = 1; use j::k; struct L { m: u8 } @g() }")

    def test_code_that_a_constant_may_run_and_assembly_get_none(self):
        text = "const fn f() { g(); }\nasm fn h() { nop; }\nfn i() { @const { j() }; }"
        self.check(text)
        self.assertEqual(cargo_rattle._Marks(text.replace("@", "")).constant, 1)

    def test_macros_get_none(self):
        self.check("macro_rules! a { ($b:expr) => { { $b; } } }\na! { fn c() { d(); } }\ne::g!(h);\nfn i() { @j!(|| { k(); }) }")

    def test_tests_get_none_as_a_program_leaves_them_out(self):
        self.check("#[test]\nfn a() { b(); }\n#[cfg(test)]\nmod c { fn d() { e(); } }\nfn g() { @h(); #[cfg(test)] i(); }")

    def test_a_mark_goes_before_attributes_and_counts_for_the_line_of_the_statement(self):
        text = "fn f() {\n    #![allow(b)]\n    #[allow(c)]\n    let d = 1;\n}\n"
        marks = cargo_rattle._Marks(text)
        self.assertEqual([(text[at:at + 2], line) for at, line, _ in marks.places], [("#[", 4)])
        self.check("fn f() { #![allow(b)] #[cfg(test)] c(); @d() }")

    def test_strings_chars_and_comments_hide_braces(self):
        self.check("fn f() { @a(\"}\\\"{\", r#\"\"}\"#, b'}', '\\'', '{', br\"}\"); /* } /* { */ */ @b::<'a>('\\u{7d}') // }\n }")

    def test_a_rs_file_has_no_contracts(self):
        self.check("fn ensures() { @let ghost = ensures { a: 1 }; @ghost }", rust=True)

    def test_what_cannot_be_read_names_its_line(self):
        for text, line in (("fn f() {\n a(;\n}", 3), ("fn f() {", 1), ("\n}", 2), ("fn f() { \"", 1), ("\n/* ", 2),
                           ("fn f()\n requires { ", 2)):
            with self.assertRaises(cargo_rattle.CannotMark) as caught:
                cargo_rattle._Marks(text)
            self.assertEqual(caught.exception.line, line, text)

    def test_very_deep_code_is_refused_in_words(self):
        with self.assertRaises(cargo_rattle.CannotMark):
            cargo_rattle._Marks("fn f() { " + "(" * 100000 + ")" * 100000 + " }")

    def test_every_line_stays_where_it_was(self):
        text = "fn f() {\r\n    a();\n\n    if b { c(); }\n}"
        marked = cargo_rattle.marked_text(text, cargo_rattle._Marks(text).places, 7)
        self.assertEqual(marked.count("\n"), text.count("\n"))
        self.assertEqual(marked.split("\n")[1], "    crate::rattle_coverage_marks::ran(7); a();")

    def test_the_folder_of_the_record_is_written_as_a_string(self):
        self.assertIn('open("C:\\\\a \\"b\\"\\\\ran.txt")', cargo_rattle.marks_module(1, 0, 'C:\\a "b"\\ran.txt'))


class Counts(unittest.TestCase):
    def ends(self, text):
        """The text with a "@" where the guard goes that writes the last counts."""
        for start in reversed(cargo_rattle._Marks(text).mains):
            text = text[:start] + "@" + text[start:]
        return text

    def test_the_guard_is_the_first_thing_in_the_programs_own_main(self):
        for text in ("fn main() {@ a(); }", "pub fn main() -> u8 always io { ⊤ }\n{@\n    b()\n}",
                     "fn main() { #![allow(c)]@ d(); }", "#[cfg(e)]\nfn main() {@ f(); }\n#[cfg(g)]\nfn main() {@ h(); }",
                     "impl A { fn main() { b(); } }\nmod c { fn main() { d(); } }\nfn e() { fn main() { f(); } }",
                     "#[cfg(test)]\nfn main() { a(); }\nfn mains() { b(); }"):
            self.assertEqual(self.ends(text.replace("@", "")), text)
        text = "fn main() { a(); }"
        self.assertEqual(cargo_rattle.marked_text(text, [], 0, cargo_rattle._Marks(text).mains),
                         "fn main() { let _rattle_coverage_end = crate::rattle_coverage_marks::End; a(); }")

    def result(self, record, lines):
        with tempfile.TemporaryDirectory() as tmp:
            made = cargo_rattle.Coverage.__new__(cargo_rattle.Coverage)
            made.record, made.lines = write(Path(tmp) / "ran.txt", record), lines
            return made.result(), made.cut_short

    def test_the_lines_of_the_record_add_up(self):
        record = "start\n0\n0\n1+40\nstart\n1\n0+3\nend\nend\n9\nx\n+4\n2+\n-1\n"
        self.assertEqual(self.result(record, [("a", 5), ("a", 7), ("b", 1)]), ({"a": {5: 5, 7: 41}, "b": {1: 0}}, False))

    def test_a_line_has_the_count_of_the_statement_that_ran_most_and_0_if_one_did_not_run(self):
        self.assertEqual(self.result("0\n1+8\n2\n", [("a", 1), ("a", 1), ("a", 1)])[0], {"a": {1: 8}})
        for record in ("0\n1\n", "0\n2\n", "1\n2\n"):
            self.assertEqual(self.result(record, [("a", 1), ("a", 1), ("a", 1)])[0], {"a": {1: 0}})

    def test_counts_are_cut_short_when_a_process_did_not_write_its_end_and_they_are_high(self):
        for record, short in (("start\n0+33\n", True), ("start\n0+32\n", False), ("start\n0+33\nend\n", False),
                              ("start\nstart\nend\n0+33\n", True), ("", False)):
            self.assertEqual(self.result(record, [("a", 1)])[1], short, record)

    def test_the_source_with_its_counts(self):
        text = cargo_rattle.counts_text({"a.rt": {2: 1200, 3: 0}}, {"a.rt": "fn f() {\n    g();\n    h();\n}\n", "b.rt": "x"})
        self.assertEqual(text, "a.rt\n                1  fn f() {\n      1200      2      g();\n"
                               "         0      3      h();\n                4  }\n")


class Report(unittest.TestCase):
    RESULT = {"src/a.rt": {3: True, 4: False, 7: False, 9: True, 11: False}, "src/b.rt": {1: True}}

    def test_the_table(self):
        lines = cargo_rattle.coverage_report(self.RESULT).split("\n")
        self.assertEqual([line.split() for line in lines], [
            ["File", "Lines", "Missed", "Run", "Missed", "lines"],
            ["src/a.rt", "5", "3", "40.0%", "4-7,", "11"], ["src/b.rt", "1", "0", "100.0%"],
            ["Total", "6", "3", "50.0%"]])

    def test_a_share_is_rounded_down(self):
        self.assertEqual(cargo_rattle._share(10000, 1), "99.9%")
        self.assertEqual(cargo_rattle._share(3, 0), "100.0%")

    def test_lcov(self):
        text = cargo_rattle.lcov_text({"src/b.rt": {1: True, 2: False}}, Path("p"))
        self.assertEqual(text, "TN:\nSF:%s\nDA:1,1\nDA:2,0\nLF:2\nLH:1\nend_of_record\n" % (Path("p") / "src/b.rt"))
        text = cargo_rattle.lcov_text({"b.rt": {1: 70, 2: 0, 3: 2}}, Path("p"))
        self.assertIn("DA:1,70\nDA:2,0\nDA:3,2\nLF:3\nLH:2\n", text)


class Command(Base):
    MAIN = "mod b;\nmod gone;\nfn main() {\n    b::c();\n    if x { y(); }\n    z();\n}\n"

    def coverage(self, folder, *argv):
        return self.run_in(folder, "coverage", "--compiler", str(self.compiler), *argv)

    def app(self, ran=()):
        folder = self.project("app")
        write(folder / "src/main.rt", self.MAIN)
        write(folder / "src/b.rt", "mod d;\npub fn c() { d::e(); }\n")
        write(folder / "src/b/d.rt", "pub fn e() {\n    f();\n}\n")
        write(folder / "src/unused.rt", "fn no() { a(); }\n")
        write(folder / "src/data.bin", "\x00{{{")
        self.fake.program_text = "printf '%s' >> '%s'; echo \"got $*\"; exit 3" % (
            "".join("%d\\n" % n for n in ran), folder / "target/coverage/ran.txt")
        return folder

    def test_the_compiler_gets_a_marked_copy_and_the_source_stays(self):
        folder = self.app()
        if not POSIX:
            self.skipTest("the stand-in's program is a shell script")
        self.coverage(folder)
        self.assertEqual((folder / "src/main.rt").read_text(), self.MAIN)
        command, = self.fake.commands("build")
        self.assertIn("--unproved", command)
        self.assertIn("app=target/coverage/marked/app/src/main.rt,core,std", command)
        copy = folder / "target/coverage/marked/app/src"
        main = (copy / "main.rt").read_text()
        self.assertIn("    crate::rattle_coverage_marks::ran(0); b::c();\n", main)
        self.assertEqual(main.count("mod rattle_coverage_marks {"), 1)
        self.assertIn("; 6] = [const", main)
        self.assertIn("ran(5); f();", (copy / "b/d.rt").read_text())
        self.assertEqual((copy / "unused.rt").read_text(), "fn no() { a(); }\n")
        self.assertEqual((copy / "data.bin").read_bytes(), b"\x00{{{")

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_the_report_and_the_programs_arguments_and_status(self):
        folder = self.app(ran=(0, 1, 3, 4, 5))
        code, out, err = self.coverage(folder, "--lcov", str(self.tmp / "out.lcov"), "--", "--bin", "q")
        self.assertEqual(code, 3, err)
        self.assertIn("exit status: 3", err)
        self.assertEqual([line.split() for line in out.splitlines()], [
            ["File", "Lines", "Missed", "Run", "Missed", "lines"],
            ["src/b.rt", "1", "0", "100.0%"], ["src/b/d.rt", "1", "0", "100.0%"],
            ["src/main.rt", "3", "1", "66.6%", "5"], ["Total", "5", "1", "80.0%"]])
        lcov = (self.tmp / "out.lcov").read_text()
        self.assertIn("SF:%s\nDA:4,1\nDA:5,0\nDA:6,1\n" % (folder / "src/main.rt"), lcov)

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_a_module_with_a_raw_name_is_counted_as_without_it(self):
        reports = []
        for mark in ("", "r#"):  # the compiler refuses `mod loop;`: only the reports are compared here
            folder = self.project("app" + mark.strip("#"))
            write(folder / "src/main.rt", "mod @math;\nmod @loop;\nmod @inline { mod @in; }\nfn main() {\n    a();\n}\n"
                  .replace("@", mark))
            write(folder / "src/math.rt", "mod @deep;\npub fn b() {\n    c();\n}\n".replace("@", mark))
            for name in ("math/deep", "loop/mod", "inline/in"):
                write(folder / "src" / (name + ".rt"), "pub fn d() {\n    e();\n}\n")
            self.fake.program_text = "printf '0\\n' >> '%s'" % (folder / "target/coverage/ran.txt")
            code, out, err = self.coverage(folder)
            self.assertEqual(code, 0, err)
            reports.append(out)
        self.assertEqual(reports[0], reports[1])
        self.assertEqual([line.split() for line in reports[1].splitlines()[1:]], [
            ["src/inline/in.rt", "1", "1", "0.0%", "2"], ["src/loop/mod.rt", "1", "1", "0.0%", "2"],
            ["src/main.rt", "1", "0", "100.0%"], ["src/math.rt", "1", "1", "0.0%", "3"],
            ["src/math/deep.rt", "1", "1", "0.0%", "2"], ["Total", "5", "4", "20.0%"]])

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_counts_come_before_the_table_and_the_note_only_with_them(self):
        folder = self.app()
        self.fake.program_text = "printf 'start\\n0+40\\n1\\n' >> '%s'" % (folder / "target/coverage/ran.txt")
        code, out, err = self.coverage(folder, "--counts")
        self.assertEqual(code, 0, err)
        self.assertIn("src/main.rt\n                1  mod b;\n", out)
        self.assertIn("\n        40      4      b::c();\n         0      5      if x { y(); }\n", out)
        self.assertLess(out.index("b::c();"), out.index("File  "))
        self.assertIn("note: a process did not end by returning from `main`", err)
        _, out, err = self.coverage(folder)
        self.assertNotIn("b::c();", out)
        self.assertNotIn("did not end by returning", err)

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_a_second_run_builds_nothing_and_forgets_the_first(self):
        folder = self.app(ran=(0,))
        self.coverage(folder)
        first = self.coverage(folder)[1]
        self.assertEqual(self.fake.steps(), ["build"])
        self.assertEqual(first.splitlines()[-1].split(), ["Total", "5", "4", "20.0%"])
        (folder / "target/coverage/app").write_text("#!/bin/sh\n")
        self.fake.program_text = "exit 0"
        code, out, _ = self.coverage(folder)
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines()[-1].split(), ["Total", "5", "5", "0.0%"])

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_each_crate_of_the_package_has_its_own_marks_with_one_numbering(self):
        folder = self.two_crates()
        for name in ("app_a", "app_b"):
            write(folder / "crates" / name / "src/lib.rt", "pub fn f() { g(); h(); }\n")
        write(folder / "src/main.rt", "fn main() {\n    a();\n}\n")
        self.fake.program_text = "printf '0\\n1\\n4\\nx\\n99\\n' >> '%s'" % (folder / "target/coverage/ran.txt")
        code, out, err = self.coverage(folder)
        self.assertEqual(code, 0, err)
        self.assertEqual([line.split()[:3] for line in out.splitlines()[1:]], [
            ["crates/app_a/src/lib.rt", "1", "0"], ["crates/app_b/src/lib.rt", "1", "1"],
            ["src/main.rt", "1", "0"], ["Total", "3", "1"]])
        text = (folder / "target/coverage/marked/app_b/src/lib.rt").read_text()
        self.assertIn("ran(0); g(); crate::rattle_coverage_marks::ran(1); h();", text)
        self.assertIn("mark + 2)", text)
        self.assertNotIn("::app_a::rattle", (folder / "target/coverage/marked/app_a/src/lib.rt").read_text())
        self.assertIn("        ::app_a::rattle_coverage_marks::end();\n", text)
        self.assertIn("::app_b::rattle_coverage_marks::end();", (folder / "target/coverage/marked/app/src/main.rt").read_text())

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_another_package_is_built_as_it_is(self):
        folder = self.app()
        write(self.work / "dep/Rattle.json", json.dumps(
            {"name": "dep", "version": "0.1.0", "crates": {"dep": {"path": ".", "deps": ["std"]}}}))
        write(self.work / "dep/src/lib.rt", "pub fn f() { g(); }\n")
        write(folder / "Rattle.json", json.dumps({"name": "app", "version": "0.1.0", "crates": {
            "app": {"path": ".", "deps": ["std", "dep"]}}, "packages": {"dep": {"version": "0.1.0", "path": "../dep"}}}))
        code, out, err = self.coverage(folder)
        self.assertEqual(code, 3, err)
        self.assertNotIn("dep", out)
        command, = self.fake.commands("build")
        root, = [part for part in command if part.startswith("dep=")]
        self.assertNotIn("coverage", root)

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_a_program_of_src_bin_is_marked_with_its_modules_and_the_library(self):
        folder = self.project("app")
        (folder / "src/main.rt").unlink()
        write(folder / "src/lib.rt", "pub fn f() { g(); }\n")
        write(folder / "src/bin/one.rt", "mod part;\nfn main() {\n    app::f();\n}\n")
        write(folder / "src/bin/part.rt", "pub fn h() { i(); }\n")
        write(folder / "src/bin/two.rt", "fn main() { j(); }\n")
        self.fake.program_text = "printf '0\\n1\\n' >> '%s'" % (folder / "target/coverage/ran.txt")
        code, out, err = self.coverage(folder, "--bin", "one")
        self.assertEqual(code, 0, err)
        self.assertEqual([line.split()[:3] for line in out.splitlines()[1:]], [
            ["src/bin/one.rt", "1", "0"], ["src/bin/part.rt", "1", "1"], ["src/lib.rt", "1", "0"],
            ["Total", "3", "1"]])
        command, = self.fake.commands("build")
        self.assertIn("bin_one=target/coverage/marked/bin_one/src/one.rt,core,std,app", command)
        self.assertIn("ran(0); app::f();", (folder / "target/coverage/marked/bin_one/src/one.rt").read_text())
        self.assertEqual((folder / "src/bin/two.rt").read_text(), "fn main() { j(); }\n")

    @unittest.skipUnless(POSIX and shutil.which("git"), "needs git, and the stand-in's program is a shell script")
    def test_a_package_from_git_is_built_from_its_commit_and_not_counted(self):
        folder, repo = self.app(ran=(0,)), self.tmp / "repo"
        os.environ["PATH"] = PATH  # the tests of builds hide it
        make_package(repo, name="tiny")
        for argv in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "c"]):
            subprocess.run(["git", "-c", "user.name=a", "-c", "user.email=a@example.org", "-c", "commit.gpgsign=false",
                            *argv], cwd=repo, check=True, capture_output=True)
        code, out, err = self.run_in(folder, "add", "--git", repo.as_uri())
        self.assertEqual(code, 0, out + err)
        manifest = json.loads((folder / "Rattle.json").read_text())
        manifest["crates"]["app"]["deps"] = ["std", "tiny"]
        write(folder / "Rattle.json", json.dumps(manifest))
        code, out, err = self.coverage(folder)
        self.assertEqual(code, 3, err)
        self.assertNotIn("tiny", out)
        command, = self.fake.commands("build")
        self.assertIn("app=target/coverage/marked/app/src/main.rt,core,std,tiny", command)
        root, = [part for part in command if part.startswith("tiny=")]
        self.assertIn("target/packages/tiny-", root)
        self.assertNotIn("rattle_coverage_marks", (folder / root[5:].split(",")[0]).read_text())

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_a_module_that_a_program_leaves_out_is_not_counted(self):
        folder = self.app()
        write(folder / "src/main.rt", "#[cfg(test)]\nmod unused;\n" + self.MAIN)
        _, out, err = self.coverage(folder)
        self.assertIn("src/b.rt", out, err)
        self.assertNotIn("src/unused.rt", out)

    @unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
    def test_what_is_not_counted_is_said(self):
        folder = self.app()
        write(folder / "src/b.rt", "pub fn c() { a(; }\n")
        write(folder / "src/main.rt", self.MAIN + "const fn k() {}\n")
        _, out, err = self.coverage(folder)
        self.assertIn("note: 1 `const fn` functions are not counted", err)
        self.assertIn("warning: src/b.rt:1: no line of this file", err)
        self.assertNotIn("src/b.rt", out)
        self.assertEqual((folder / "target/coverage/marked/app/src/b.rt").read_text(), "pub fn c() { a(; }\n")

    def test_a_failed_build_exits_101_and_says_that_it_was_a_marked_copy(self):
        folder = self.app()
        self.fake.fail_on = "build"
        code, out, err = self.coverage(folder)
        self.assertEqual((code, out), (101, ""))
        self.assertIn("a copy of the package with marks in it", err)

    def test_a_program_that_cannot_be_read_and_a_library_alone_are_refused(self):
        folder = self.app()
        write(folder / "src/main.rt", "fn main() { a(; }\n")
        code, _, err = self.coverage(folder)
        self.assertEqual(code, 1)
        self.assertIn("could not read src/main.rt:1", err)
        (folder / "src/main.rt").rename(folder / "src/lib.rt")
        code, _, err = self.coverage(folder)
        self.assertEqual(code, 1)
        self.assertIn("no program", err)
        self.assertEqual(self.fake.calls, [])

    @unittest.skipUnless(POSIX, "links need a privilege on Windows")
    def test_a_link_in_the_place_of_the_copy_is_refused_and_not_followed(self):
        folder = self.app()
        precious = write(self.tmp / "precious/keep.txt", "mine").parent
        (folder / "target/coverage").mkdir(parents=True)
        os.symlink(precious, folder / "target/coverage/marked")
        code, _, _ = self.coverage(folder)
        self.assertEqual(code, 1)
        self.assertEqual([p.name for p in precious.iterdir()], ["keep.txt"])


@unittest.skipUnless(POSIX, "the stand-in's programs are shell scripts")
class Tests(Base):
    """`coverage --test`, with a stand-in that lists tests and makes the program that runs them."""
    LIST = "a1 app::tests::one\na2 app::tests::two\na3 app::tests::three panics 626f6f6d\na4 app::tests::four ignored\n"

    def setUp(self):
        super().setUp()
        fake, self.lists, self.runs = self.fake, {"app": self.LIST}, {}

        def compiler(command, cwd):
            name = command[command.index("--crate-name") + 1]
            if command[1] == "test-list" and name not in self.lists:
                fake.calls.append((list(command), Path(cwd)))
                return 1, "", "error: `%s` has no tests\n" % name
            if command[1] == "build":
                fake.program_text = self.runs["io" if "io_tests" in " ".join(command) else "plain"]
            done = fake(command, cwd)
            if command[1] == "test-list" and done[0] == 0:
                write(Path(cwd) / command[command.index("--output") + 1], self.lists[name])
            return done
        patcher = mock.patch.object(cargo_rattle, "run_compiler", compiler)
        patcher.start()
        self.addCleanup(patcher.stop)

    def case(self, **ends):
        """A shell program that ends as "ends" says for the id of a test, and else has no such test."""
        return "case $1 in %s *) exit 52;; esac" % " ".join("%s) %s;;" % end for end in ends.items())

    def app(self):
        folder = self.project("app")
        write(folder / "src/main.rt", "fn main() {\n    a();\n    b();\n}\n#[cfg(test)]\nmod tests {}\n")
        record = folder / "target/coverage/ran.txt"
        panic = "echo \"thread 'main' panicked at src/main.rt:1:1:\" >&2; echo 'a boom' >&2; kill -ILL $$"
        self.runs = {"plain": self.case(a1="printf '0\\n' >> '%s'; exit 50" % record, a3=panic),
                     "io": self.case(a2="exit 50")}
        return folder

    def coverage(self, folder, *argv):
        return self.run_in(folder, "coverage", "--test", "--compiler", str(self.compiler), *argv)

    def test_each_test_runs_and_the_report_follows(self):
        folder = self.app()
        code, out, err = self.coverage(folder)
        self.assertEqual(code, 0, out + err)
        self.assertIn("running 4 tests of `app`\ntest app::tests::one ... ok\ntest app::tests::two ... ok\n"
                      "test app::tests::three ... ok\ntest app::tests::four ... ignored\n", out)
        self.assertIn("test result: ok. 3 passed; 0 failed; 1 ignored; 0 filtered out", out)
        self.assertEqual(out.splitlines()[-1].split(), ["Total", "2", "1", "50.0%"])
        self.assertIn("nothing was proved", err)

    def test_the_commands(self):
        folder = self.app()
        self.coverage(folder)
        self.assertEqual(self.fake.steps(), ["test-list"] + ["interface", "bodies", "object"] * 2 + ["build"]
                         + ["interface", "bodies", "object", "build"])
        for step in ("interface", "bodies"):
            tested, runner, io_runner = self.fake.commands(step)
            self.assertIn("--tests", tested)
            self.assertNotIn("--tests", runner + io_runner)
            self.assertIn("target/coverage/tests/app.tests.rti", runner)
        self.assertEqual([c[c.index("--output") + 1] for c in self.fake.commands("object")],
                         ["target/coverage/tests/" + name for name in
                          ("app.tests.rts", "app.run_tests.rts", "app.run_io_tests.rts")])
        build = self.fake.commands("build")[0]
        self.assertIn("--unproved", build)
        self.assertIn("app=target/coverage/tests/app.tests.rti,core,std", build)
        self.assertIn("rattle_coverage_tests=target/coverage/tests/app.run_tests.rti,core,alloc,std,app", build)
        made = folder / "target/coverage/tests"
        plain, with_io = ((made / name).read_text(encoding="utf-8") for name in ("app.run_tests.rt", "app.run_io_tests.rt"))
        self.assertIn("builtin # with_tests }", plain)
        self.assertIn("fn main() -> u8\n{\n    let _end = ::app::rattle_coverage_marks::End;\n    the_tests!", plain)
        self.assertIn("builtin # with_io_tests }", with_io)
        self.assertIn("fn main() -> u8 always io { ⊤ }\n{", with_io)

    def test_a_second_run_only_lists(self):
        folder = self.app()
        self.coverage(folder)
        self.fake.calls.clear()
        code, out, _ = self.coverage(folder)
        self.assertEqual((code, self.fake.steps()), (0, ["test-list"]), out)

    def test_another_text_of_the_runner_is_built_again_and_other_threads_are_not(self):
        folder = self.app()
        self.coverage(folder, "-j", "2")
        for build in self.fake.commands("build"):
            self.assertEqual(build[build.index("--threads") + 1], "2")
        self.fake.calls.clear()
        self.coverage(folder, "-j", "3")
        self.assertEqual(self.fake.steps(), ["test-list"])
        with mock.patch.object(cargo_rattle, "_TEST_PROGRAM", cargo_rattle._TEST_PROGRAM + "// newer\n"):
            self.coverage(folder)
        self.assertEqual(self.fake.steps(), ["test-list"] * 2 + ["interface", "bodies", "object", "build"] * 2)

    def test_a_dependency_that_goes_builds_the_tests_again(self):
        folder = self.two_crates()
        write(folder / "src/main.rt", "fn main() {\n    a();\n}\n")
        self.lists = {"app": "a1 app::tests::one\n"}
        self.runs = {"plain": self.case(a1="exit 50")}
        for user, again in (("app", []), ("app_b", ["app_b"])):
            self.fake.calls.clear()
            self.assertEqual(self.coverage(folder, "--bin", "app")[0], 0)
            self.fake.calls.clear()
            self.assertEqual(self.coverage(folder, "--bin", "app")[0], 0)
            self.assertEqual(self.fake.steps(), ["test-list"])
            manifest = json.loads((folder / "Rattle.json").read_text(encoding="utf-8"))
            manifest["crates"][user]["deps"].remove("app_a")
            write(folder / "Rattle.json", json.dumps(manifest))
            self.fake.calls.clear()
            self.assertEqual(self.coverage(folder, "--bin", "app")[0], 0)
            built = [c[c.index("--crate-name") + 1] for c in self.fake.commands("bodies")]
            self.assertEqual(built, again + ["app", "rattle_coverage_tests"])
            self.assertEqual(len(self.fake.commands("build")), 1)

    def test_words_choose_tests_and_the_second_program_is_built_only_when_needed(self):
        folder = self.app()
        code, out, err = self.coverage(folder, "--", "one", "four")
        self.assertEqual(code, 0, err)
        self.assertIn("1 passed; 0 failed; 1 ignored; 2 filtered out", out)
        self.assertEqual(self.fake.steps().count("build"), 1)
        code, _, err = self.coverage(folder, "--", "--exact")
        self.assertEqual(code, 1)
        self.assertIn("only parts of test names", err)

    def test_a_failure_is_shown_with_its_reason_and_the_report_still_comes(self):
        folder = self.app()
        self.runs = {"plain": self.case(a1="echo said; exit 0", a2="exit 51", a3="exit 50"), "io": self.case()}
        code, out, err = self.coverage(folder, "--lcov", str(self.tmp / "lcov"))
        self.assertEqual(code, 101)
        self.assertIn("---- app::tests::one: ended early (exit status: 0) ----\nsaid\n", out)
        self.assertIn("---- app::tests::two: returned an error ----", out)
        self.assertIn("---- app::tests::three: did not panic, and has `should_panic` ----", out)
        self.assertIn("test result: FAILED. 0 passed; 3 failed; 1 ignored; 0 filtered out", out)
        self.assertEqual(out.splitlines()[-1].split(), ["Total", "2", "2", "0.0%"])
        self.assertIn("error: 3 tests failed", err)
        self.assertTrue((self.tmp / "lcov").is_file())

    def test_each_crate_of_the_package_is_tested_or_the_one_that_is_named(self):
        folder = self.two_crates()
        write(folder / "src/main.rt", "fn main() {\n    a();\n}\n")
        self.lists = {"app": "a1 app::one\n", "app_a": "b1 app_a::one\n"}
        self.runs = {"plain": self.case(a1="exit 50", b1="exit 50")}
        code, out, err = self.coverage(folder)
        self.assertEqual(code, 0, out + err)
        self.assertEqual(re.findall("of `(.*)`", out), ["app_a", "app"])
        self.assertIn("target/coverage/tests/app_b.rts", " ".join(sum(self.fake.commands("object"), [])))
        code, out, _ = self.coverage(folder, "--bin", "app")
        self.assertEqual((code, re.findall("of `(.*)`", out)), (0, ["app"]))
        self.lists = {}
        code, _, err = self.coverage(folder)
        self.assertEqual(code, 1)
        self.assertIn("no `#[test]` in `app`", err)

    def test_what_does_not_compile_ends_the_command(self):
        for step in ("test-list", "interface", "object", "build"):
            with self.subTest(step=step):
                folder = self.app() if step == "test-list" else folder
                shutil.rmtree(folder / "target", ignore_errors=True)
                self.fake.fail_on = step
                code, out, err = self.coverage(folder)
                self.assertEqual(code, 101)
                self.assertIn("could not compile `app`", err)
                self.assertNotIn("Total", out)

    def test_a_test_that_does_not_end_is_stopped(self):
        folder = self.app()
        self.runs["plain"] = self.case(a1="echo begun; exec /bin/sleep 60")
        with mock.patch.object(cargo_rattle, "_TEST_SECONDS", 1):
            code, out, _ = self.coverage(folder, "--", "one")
        self.assertEqual(code, 101)
        self.assertIn("one: still ran after 1 seconds ----\nbegun\n", out)


class WindowsTests(Base):
    windows = True

    def test_they_are_refused_in_words(self):
        code, _, err = self.run_in(self.project("app"), "coverage", "--test", "--compiler", str(self.compiler))
        self.assertEqual((code, self.fake.calls), (1, []))
        self.assertIn("coverage --test is not available for Windows yet", err)


class HowATestEnds(unittest.TestCase):
    def test_a_panic_and_its_message(self):
        how = lambda status, err, text="boom": cargo_rattle.test_failure(
            "panics " + text.encode().hex(), status, err)
        self.assertIsNone(how(-4, "panicked: a boom\n"))
        self.assertIsNone(how(132, "thread 'x' panicked at a.rt:1:2:\na boom\n"))
        self.assertIsNone(how(-4, "", ""))
        self.assertIn("does not have \"boom\"", how(-4, "boom\nthread 'x' panicked at boom.rt:1:2:\nno\n"))
        self.assertIn("printed no message", how(-4, "boom\n"))
        self.assertIn("without a panic", how(-11, "panicked: boom"))
        self.assertIn("did not panic", how(50, ""))
        self.assertIsNone(cargo_rattle.test_failure("panics", -4, ""))
        self.assertEqual(cargo_rattle.test_failure("", -4, ""), "panicked")
        self.assertEqual(cargo_rattle.test_failure("", -11, "panicked: no\n"), "panicked")
        self.assertIn("ended early (signal: 11", cargo_rattle.test_failure("", -11, ""))
        self.assertIsNone(cargo_rattle.test_failure("", 50, ""))


@unittest.skipUnless(POSIX, "the stand-in's program is a shell script")
class InAWorkspace(InWorkspace):
    def test_the_member_that_is_named_is_counted_and_what_it_uses_is_not(self):
        self.fake.program_text = "printf '0\\n' >> '%s'" % (self.root / "target/coverage/ran.txt")
        for folder, argv in ((".", ["-p", "one"]), (".", ["--bin", "one"]), ("apps/one", [])):
            with self.subTest(folder=folder, argv=argv):
                out, _ = self.good(folder, "coverage", *argv)
                self.assertEqual([line.split()[:3] for line in out.splitlines()[1:]],
                                 [["src/main.rt", "1", "0"], ["Total", "1", "0"]])
        self.assertEqual(self.programs(), ["one"])
        self.assertFalse((self.root / "apps/one/target").exists())
        self.assertFalse((self.root / "target/coverage/marked/util").exists())

    def test_two_programs_need_a_name_and_a_member_without_one_is_refused(self):
        self.assertIn("one (one), two (two)", self.refused(".", "coverage"))
        self.assertIn("no program", self.refused(".", "coverage", "-p", "util"))

    def test_the_tests_of_one_member_run_and_of_several_are_refused(self):
        self.assertIn("one member at a time: name it with -p; the members are: one, two, util",
                      self.refused(".", "coverage", "--test"))
        self.fake.fail_on = "test-list"
        for folder, argv in ((".", ["-p", "util"]), ("util", [])):
            _, _, err = self.cargo(folder, "coverage", "--test", *argv)
            self.assertIn("util", err)
            command, = self.fake.commands("test-list")
            self.assertEqual(command[command.index("--crate-name") + 1], "util")
            self.assertTrue(command[-1].endswith("/target/coverage/marked/util/src/lib.rt"), command)
            del self.fake.calls[:]


@unittest.skipUnless(os.environ.get("RATTLE_COMPILER"), "set RATTLE_COMPILER to a compiler package")
class RealCompiler(unittest.TestCase):
    MAIN = """\
mod shapes;

/// Doubles.
#[total]
fn double(x: u8) -> u8
    requires { x < 128 }
    ensures { result ≡ x + x }
{
    x + x
}

fn main() {
    println!("{}", double(21));
    let shape = shapes::Shape { w: 2, h: { 3 } };
    if shapes::area(&shape) > 100 {
        println!("big");
    }
    match std::env::args().nth(1).as_deref() {
        Some("exit") => {
            std::process::exit(3);
        }
        Some("panic") => {
            panic!("asked");
        }
        _ => {}
    }
    let twice = |x: u32| { x << 1 };
    println!("{}", twice(4));
}
"""
    SHAPES = """\
#[derive(Drop)]
pub struct Shape {
    pub w: u32,
    pub h: u32,
}

pub fn area(shape: &Shape) -> u32 {
    shape.w * shape.h
}

pub fn unused() {
    loop {
        break;
    }
}
"""

    def test_a_marked_program_does_what_it_did_and_the_report_is_right(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve() / "app"
            write(folder / "Rattle.json", json.dumps({"name": "app", "version": "0.1.0", "crates": {
                "app": {"path": ".", "deps": ["std"]}}}))
            write(folder / "src/main.rt", self.MAIN)
            write(folder / "src/shapes.rt", self.SHAPES)
            for word, status, missed in (("", 0, "16, 20-23"), ("exit", 3, "16, 23-28"), ("panic", 101, "16, 20, 27-28")):
                done = subprocess.run([sys.executable, str(SCRIPT), "coverage", "--", *filter(None, [word])], cwd=folder,
                                      capture_output=True, text=True, encoding="utf-8")
                self.assertEqual(done.returncode, status, done.stderr)
                self.assertTrue(done.stdout.startswith("42\n"), done.stdout)
                self.assertEqual("\n8\n" in done.stdout, word == "")
                main, shapes = [line for line in done.stdout.splitlines() if line.startswith("src/")]
                self.assertEqual(main.split(None, 4)[4], missed)
                self.assertEqual(shapes.split(None, 4)[4], "12-13")

    VALUES = """\
struct Loud(u8);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
impl Loud {
    fn value(&self) -> u8 {
        self.0
    }
}

fn name(x: u8) -> &'static str {
    match x {
        0 => "none",
        1 | 2 => {
            "few"
        }
        n if n > 200 => return "lots",
        _ => match x % 2 {
            0 => "even",
            _ => "odd",
        },
    }
}

fn main() {
    println!("{} {} {}", name(1), name(9), name(201));
    let got = match std::env::args().count() {
        0 => 0,
        _ => Loud(7).value(), // the temporary goes here
    };
    println!("got {}", got);
    let add = |x: u8|
        x + got;
    let unused = |x: u8|
        x + 1;
    println!("{}", [1u8, 2].iter().map(|x| add(*x)).fold(0, |a, b| a + b));
    let _ = &unused;
}
"""

    def test_match_arms_and_closures_without_braces(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve() / "app"
            write(folder / "Rattle.json", json.dumps({"name": "app", "version": "0.1.0", "crates": {
                "app": {"path": ".", "deps": ["std"]}}}))
            write(folder / "src/main.rt", self.VALUES)
            said = {}
            for command in ("run", "coverage"):
                done = subprocess.run([sys.executable, str(SCRIPT), command], cwd=folder,
                                      capture_output=True, text=True, encoding="utf-8")
                self.assertEqual(done.returncode, 0, done.stderr)
                said[command] = done.stdout
            self.assertEqual(said["run"], "few odd lots\ndrop 7\ngot 7\n17\n")
            self.assertTrue(said["coverage"].startswith(said["run"]), said["coverage"])
            main, = [line for line in said["coverage"].splitlines() if line.startswith("src/")]
            self.assertEqual(main.split(None, 4)[4], "15, 21, 30, 37")


    BUSY = """\
fn spin(n: u32) -> u32 {
    let mut sum = 0;
    for i in 0..n {
        sum += i % 7;
    }
    sum
}

struct Last;
impl Drop for Last {
    fn drop(&mut self) {
        println!("{}", spin(37));
    }
}

fn main() {
    let _last = Last;
    let worker = std::thread::spawn(|| spin(700));
    println!("{}", spin(1000) + worker.join());
    middle::touch();
    if std::env::args().nth(1).is_some() {
        std::process::exit(0);
    }
}
"""

    def test_how_often_each_line_ran(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve() / "app"
            write(folder / "Rattle.json", json.dumps({"name": "top", "version": "0.1.0", "crates": {
                "top": {"path": ".", "deps": ["std", "middle"]},
                "middle": {"path": "middle", "deps": ["std", "low"]}, "low": {"path": "low", "deps": ["std"]}}}))
            write(folder / "src/main.rt", self.BUSY)
            write(folder / "middle/src/lib.rt", "pub use low::touch;\n")  # no statement of its own
            write(folder / "low/src/lib.rt", "pub fn touch() {\n    for i in 0..101 {\n        one(i);\n    }\n}\n"
                                             "fn one(_: u32) {\n    let _ = 0;\n}\n")
            # with an exit the thread's and the loop's hits are in steps: 1700 of 64, and 101 of 4
            for argv, short, spun, touched in (([], False, 1737, 101), (["--", "exit"], True, 1664, 100)):
                done = subprocess.run([sys.executable, str(SCRIPT), "coverage", "--counts", "--lcov", "lcov", *argv],
                                      cwd=folder, capture_output=True, text=True, encoding="utf-8")
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertEqual("a count above 32 can be" in done.stderr, short, done.stderr)
                self.assertIn("%10d      4          sum += i %% 7;\n" % spun, done.stdout)
                self.assertIn("%10d      2      let mut sum = 0;\n" % (2 if short else 3), done.stdout)
                lcov = (folder / "lcov").read_text()
                self.assertIn("DA:2,1\nDA:3,%d\nDA:7,%d\nLF:3\nLH:3\n" % (touched, touched), lcov)

    LOW = """\
#[derive(Drop)]
pub struct Low {
    pub value: u32,
}

pub fn low(x: u32) -> Low {
    if x > 100 {
        return Low { value: 100 };
    }
    Low { value: x }
}

#[cfg(test)]
mod tests {
    #[test]
    fn small() {
        assert!(super::low(3).value == 3);
    }
}
"""
    TOP = """\
fn pick(x: u32) -> u32 {
    match x {
        0 => 1,
        _ => middle::middle(x).value,
    }
}

fn main() {
    println!("{}", pick(1));
}

#[cfg(test)]
mod tests {
    #[test]
    fn zero() {
        assert!(super::pick(0) == 1);
    }

    #[test]
    fn with_io() -> u8
        always io { ⊤ }
    {
        println!("picked {}", super::pick(5));
        1
    }

    #[test]
    fn early() {
        std::process::exit(0);
    }

    #[test]
    #[ignore]
    fn later() {}
}
"""

    def test_the_tests_of_a_chain_of_crates(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve() / "app"
            write(folder / "Rattle.json", json.dumps({"name": "top", "version": "0.1.0", "crates": {
                "top": {"path": ".", "deps": ["std", "middle"]},
                "middle": {"path": "middle", "deps": ["std", "low"]}, "low": {"path": "low", "deps": ["std"]}}}))
            write(folder / "src/main.rt", self.TOP)
            write(folder / "middle/src/lib.rt", "pub fn middle(x: u32) -> low::Low {\n    low::low(x)\n}\n")
            write(folder / "low/src/lib.rt", self.LOW)
            for words, status, missed in (((), 101, {"low": "8", "middle": "", "src": "9"}),
                                          (("small", "zero"), 0, {"low": "8", "middle": "2", "src": "4-9"})):
                done = subprocess.run([sys.executable, str(SCRIPT), "coverage", "--test", "--", *words], cwd=folder,
                                      capture_output=True, text=True, encoding="utf-8")
                self.assertEqual(done.returncode, status, done.stdout + done.stderr)
                self.assertIn("test low::tests::small ... ok\n", done.stdout)
                self.assertIn("test top::tests::zero ... ok\n", done.stdout)
                if not words:
                    self.assertIn("test top::tests::later ... ignored\n", done.stdout)
                    self.assertIn("top::tests::with_io: returned an error ----\npicked 5\n", done.stdout)
                    self.assertIn("top::tests::early: ended early (exit status: 0) ----\n", done.stdout)
                report = done.stdout[done.stdout.index("\nFile "):].splitlines()[2:-1]
                self.assertEqual({row.split("/")[0]: " ".join(row.split()[4:]) for row in report}, missed)


if __name__ == "__main__":
    unittest.main()
