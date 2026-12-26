# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for a program that calls the C library: `build` and `run` link it through an image, as the Bazel
rules do, when a C compiler is in PATH.

The compiler and the C compiler are stand-ins (as in test_build.py): `run_compiler` records each command
line and writes the files that the real step would write. The compiler's `build` step refuses a program
that calls foreign code, with the words of the real one, and so the tests see the longer way start only
then. The last layer runs the real compiler and the real `cc` on a real package, and runs only when
$RATTLE_COMPILER names a compiler package and a C compiler is in PATH.

Run: python3 -m unittest discover -s tests -v
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from test_build import Base, Fake, POSIX, STD, write
from test_cargo_rattle import SCRIPT, cargo_rattle

NEEDS_IMAGE = "error: the program calls foreign code through `getpid`, so it needs an `--image`\n"
NO_OBJECT = ("error: `hello::getpid` calls a function that no object defines, and a proved program has "
             "no foreign code\nnote: to call foreign code, link what `object -O3 --whole-program` writes\n")


class Foreign(Fake):
    """The stand-in for a program that calls `getpid`: `build` refuses it, the longer steps work."""

    def __init__(self, release_says=NO_OBJECT, **kwargs):
        super().__init__(**kwargs)
        self.refusal = NEEDS_IMAGE
        self.release_says = release_says
        self.cc_status, self.cc_err = 0, ""

    def __call__(self, command, cwd):
        name = Path(command[0]).name
        if name in ("cc", "gcc", "clang"):
            self.calls.append((list(command), Path(cwd)))
            if self.cc_status == 0:
                Path(command[command.index("-o") + 1]).write_bytes(b"image")
            return self.cc_status, "", self.cc_err
        if command[1] == "build" and self.refusal:
            self.calls.append((list(command), Path(cwd)))
            return 1, "", ("note: this build checks no proof\n" + (self.release_says if "-O3" in command
                                                                 else self.refusal))
        if command[1] == "imports":
            self.calls.append((list(command), Path(cwd)))
            Path(command[command.index("--output") + 1]).write_bytes(b"imports")
            return 0, "", ""
        if command[1] == "link":
            self.calls.append((list(command), Path(cwd)))
            out = Path(cwd) / command[command.index("--output") + 1]
            out.write_text("#!/bin/sh\n%s\n" % self.program_text, encoding="utf-8")
            out.chmod(0o755)
            return 0, "", ""
        return super().__call__(command, cwd)

    def tools(self):
        return [Path(c[0]).name if Path(c[0]).name in ("cc", "gcc", "clang") else c[1] for c, _ in self.calls]


class ForeignBase(Base):
    def setUp(self):
        super().setUp()
        self.fake = Foreign()
        patcher = mock.patch.object(cargo_rattle, "run_compiler", self.fake)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.bin = self.tmp / "bin"
        self.put_cc("cc")
        os.environ["PATH"] = str(self.bin)

    def put_cc(self, name):
        write(self.bin / name, "#!/bin/sh\n")
        (self.bin / name).chmod(0o755)

    def libc_program(self, name="hello"):
        folder = self.project(name)
        write(folder / "src/main.rt",
              'unsafe extern "C" { fn getpid() -> i32; }\nfn main() { println!("{}", unsafe { getpid() }); }\n')
        return folder


class Link(ForeignBase):
    def test_a_program_with_no_foreign_code_builds_as_before(self):
        self.fake.refusal = None
        folder = self.project()
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.tools(), ["build"])
        self.assertNotIn("Linking", err)

    def test_the_program_that_calls_libc_is_linked_through_an_image(self):
        folder = self.libc_program()
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.tools(), ["build", "interface", "bodies", "object", "imports", "cc",
                                             "link"])
        self.assertTrue((folder / "target/debug/hello").is_file())
        self.assertIn("Linking `hello` with libc through cc (the program calls foreign code through "
                      "`getpid`)", err)
        self.assertEqual(err.count("nothing was proved"), 1)
        self.assertNotIn("--image`", err)  # the compiler's refusal is not shown: it was answered
        self.assertNotIn("error", err)

    def test_the_c_compiler_gets_only_the_imports_and_libc(self):
        folder = self.libc_program()
        self.build(folder)
        (cc,) = [c for c, _ in self.fake.calls if Path(c[0]).name == "cc"]
        out = folder / "target/debug"
        self.assertEqual(cc, [str(self.bin / "cc"), "-o", str(out / ".hello.image"),
                              str(out / ".hello.imports.o"), "-lc"])

    def test_link_takes_the_image_the_crates_objects_and_the_librarys(self):
        folder = self.libc_program()
        self.build(folder)
        (link,) = self.fake.commands("link")
        out = folder / "target/debug"
        self.assertEqual(link[:3], [str(self.compiler / "rattle"), "link", "--unproved"])
        self.assertEqual(link[link.index("--image") + 1], str(out / ".hello.image"))
        self.assertEqual(link[link.index("--crate-name") + 1], "hello")
        objects = link[link.index("--output") + 2:]
        self.assertEqual(objects, [str(out / "hello.rto")] + [str(self.compiler / "std" / (lib + ".rts"))
                                                              for lib in STD])
        (imports,) = self.fake.commands("imports")
        self.assertEqual(imports[imports.index("--output") + 2:], objects)

    def test_nothing_of_the_longer_way_is_left_in_target(self):
        folder = self.libc_program()
        self.build(folder)
        left = sorted(p.name for p in (folder / "target/debug").iterdir())
        self.assertNotIn(".hello.image", left)
        self.assertNotIn(".hello.imports.o", left)
        self.assertFalse(any(".part" in n for n in left), left)

    def test_a_debug_build_has_no_o3_and_a_release_build_has_it_in_every_step_that_makes_code(self):
        folder = self.libc_program()
        self.build(folder)
        self.assertFalse([c for c, _ in self.fake.calls if "-O3" in c and c[1] != "build"])
        code, _, err = self.build(folder, "--release")
        self.assertEqual(code, 0, err)
        objects = self.fake.commands("object")
        self.assertIn("-O3", objects[-1])
        self.assertTrue((folder / "target/release/hello").is_file())
        self.assertIn("`release` profile [optimized]", err)
        self.assertNotIn("slower", err)

    def test_the_refusal_of_an_o3_build_is_answered_as_well(self):
        folder = self.libc_program()
        self.fake.release_says = NO_OBJECT
        code, _, err = self.build(folder, "--release")
        self.assertEqual(code, 0, err)
        self.assertIn("through `getpid`)", err)  # the name of the function, without its crate

    def test_the_crates_below_are_linked_too_and_in_order(self):
        folder = self.two_crates()
        write(folder / "src/main.rt", "fn main() {}\n")
        self.build(folder)
        (link,) = self.fake.commands("link")
        out = folder / "target/debug"
        objects = [Path(o).name for o in link[link.index("--output") + 2:]][:3]
        self.assertEqual(objects, ["app.rto", "app_b.rto", "app_a.rto"])
        self.assertEqual(len(self.fake.commands("object")), 3)

    def test_a_second_build_changes_nothing_and_runs_nothing(self):
        folder = self.libc_program()
        self.build(folder)
        self.fake.calls.clear()
        code, _, err = self.build(folder)
        self.assertEqual((code, self.fake.calls), (0, []), err)

    def test_a_program_that_is_known_to_call_foreign_code_does_not_try_the_short_way_again(self):
        folder = self.libc_program()
        self.build(folder)
        (folder / "target/debug/hello").unlink()
        self.fake.calls.clear()
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertNotIn("build", self.fake.tools())
        self.assertEqual(self.fake.tools()[-3:], ["imports", "cc", "link"])

    def test_a_source_that_changed_tries_the_short_way_again(self):
        folder = self.libc_program()
        self.build(folder)
        write(folder / "src/main.rt", "fn main() {}\n")
        self.fake.refusal = None
        self.fake.calls.clear()
        code, _, err = self.build(folder)
        self.assertEqual((code, self.fake.tools()), (0, ["build"]), err)
        self.assertNotIn("Linking", err)

    def test_a_source_that_was_put_back_after_a_build_read_another_tries_the_short_way(self):
        folder = self.project()
        main = folder / "src/main.rt"
        old = main.read_text(encoding="utf-8")

        def save_and_compile(command, cwd):  # the build has begun, and now the program calls `getpid`
            write(main, 'unsafe extern "C" { fn getpid() -> i32; }\nfn main() { unsafe { getpid(); } }\n')
            return self.fake(command, cwd)
        with mock.patch.object(cargo_rattle, "run_compiler", save_and_compile):
            self.assertEqual(self.build(folder)[0], 0)
        write(main, old)
        self.fake.refusal = None
        self.fake.calls.clear()
        code, _, err = self.build(folder)
        self.assertEqual((code, self.fake.tools()), (0, ["build"]), err)

    def test_another_error_of_the_compiler_is_shown_and_starts_no_longer_way(self):
        folder = self.libc_program()
        self.fake.refusal = "error: expected `u8`, found `&str`\n"
        code, _, err = self.build(folder)
        self.assertEqual(code, 101)
        self.assertIn("expected `u8`, found `&str`", err)
        self.assertIn("could not compile `hello`", err)
        self.assertEqual(self.fake.tools(), ["build"])

    def test_a_library_is_built_as_before(self):
        folder = self.libc_program()
        write(folder / "src/lib.rt", "pub fn f() {}\n")
        os.unlink(folder / "src/main.rt")
        code, _, err = self.build(folder, "--lib")
        self.assertEqual(code, 0, err)
        self.assertNotIn("build", self.fake.tools())
        self.assertNotIn("imports", self.fake.tools())

    def test_check_never_links(self):
        folder = self.libc_program()
        code, _, err = self.run_in(folder, "check", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fake.tools(), ["interface", "bodies"])

    @unittest.skipUnless(POSIX, "the stand-in makes a shell script as the program")
    def test_run_starts_the_program_that_was_linked(self):
        folder = self.libc_program()
        self.fake.program_text = "echo linked"
        code, out, err = self.run_in(folder, "run", "--compiler", str(self.compiler))
        self.assertEqual(code, 0, err)
        self.assertIn("Running `target/debug/hello`", err)
        self.assertEqual(self.fake.tools()[-1], "link")


class NoCCompiler(ForeignBase):
    def assert_refused(self, folder):
        code, _, err = self.build(folder)
        self.assertEqual(code, 101, err)
        self.assertIn("calls foreign code through `getpid`", err)
        self.assertIn("needs a C compiler (`cc`, `gcc` or `clang`)", err)
        self.assertIn("apt install gcc", err)
        self.assertFalse((folder / "target/debug/hello").exists())
        self.assertEqual(self.fake.tools(), ["build"])  # nothing was compiled for nothing
        return err

    def test_without_a_c_compiler_the_message_says_what_is_missing_and_how_to_get_it(self):
        os.environ["PATH"] = str(self.tmp / "empty")
        self.assert_refused(self.libc_program())

    def test_a_c_compiler_in_the_project_folder_is_not_used(self):
        folder = self.libc_program()
        write(folder / "cc", "#!/bin/sh\n")
        (folder / "cc").chmod(0o755)
        os.environ["PATH"] = os.pathsep.join(["", ".", str(self.tmp / "empty")])
        self.assert_refused(folder)

    def test_a_relative_entry_of_path_is_not_used(self):
        folder = self.libc_program()
        write(folder / "tools/gcc", "#!/bin/sh\n")
        (folder / "tools/gcc").chmod(0o755)
        os.environ["PATH"] = "tools"
        self.assert_refused(folder)

    @unittest.skipUnless(POSIX, "Windows has no execute bit")
    def test_a_file_that_cannot_run_is_not_a_c_compiler(self):
        (self.bin / "cc").chmod(0o644)
        self.assert_refused(self.libc_program())

    def test_without_one_a_program_with_no_foreign_code_still_builds(self):
        self.fake.refusal = None
        os.environ["PATH"] = str(self.tmp / "empty")
        code, _, err = self.build(self.project())
        self.assertEqual(code, 0, err)

    def test_cc_comes_first_then_gcc_then_clang(self):
        for name in ("clang", "gcc"):
            self.put_cc(name)
        os.unlink(self.bin / "cc")
        self.assertEqual(cargo_rattle.find_c_compiler().name, "gcc")
        os.unlink(self.bin / "gcc")
        self.assertEqual(cargo_rattle.find_c_compiler().name, "clang")
        self.put_cc("cc")
        self.assertEqual(cargo_rattle.find_c_compiler().name, "cc")

    def test_the_search_is_the_one_of_the_rattle_compiler(self):
        with mock.patch.object(cargo_rattle, "which_on_path", return_value=None) as search:
            self.assertIsNone(cargo_rattle.find_c_compiler())
        self.assertEqual([c.args[0] for c in search.call_args_list], ["cc", "gcc", "clang"])


class Failures(ForeignBase):
    def test_a_c_compiler_that_fails_says_that_only_libc_is_linked_and_leaves_no_program(self):
        folder = self.libc_program()
        self.fake.cc_status, self.fake.cc_err = 1, "undefined reference to `sqlite3_open'\n"
        code, _, err = self.build(folder)
        self.assertEqual(code, 101)
        self.assertIn("undefined reference to `sqlite3_open'", err)
        self.assertIn("only libc is linked", err)
        self.assertIn("could not compile `hello`", err)
        self.assertFalse((folder / "target/debug/hello").exists())
        self.assertNotIn("link", self.fake.tools())
        left = sorted(p.name for p in (folder / "target/debug").iterdir())
        self.assertNotIn(".hello.imports.o", left)

    def test_a_failed_step_of_the_longer_way_stops_it(self):
        folder = self.libc_program()
        self.fake.fail_on = "object"
        code, _, err = self.build(folder)
        self.assertEqual(code, 101)
        self.assertNotIn("imports", self.fake.tools())
        self.assertNotIn("cc", self.fake.tools())
        self.assertFalse((folder / "target/debug/hello").exists())

    def test_after_a_failure_the_next_build_tries_again(self):
        folder = self.libc_program()
        self.fake.cc_status = 1
        self.assertEqual(self.build(folder)[0], 101)
        self.fake.cc_status = 0
        code, _, err = self.build(folder)
        self.assertEqual(code, 0, err)
        self.assertTrue((folder / "target/debug/hello").is_file())

    def test_a_package_of_the_library_that_lacks_its_objects_is_named(self):
        folder = self.libc_program()
        (self.compiler / "std/core.rts").unlink()
        code, _, err = self.build(folder)
        self.assertEqual(code, 101)
        self.assertIn("core.rts is missing from the compiler package", err)


class Windows(ForeignBase):
    windows = True

    def test_windows_says_that_it_makes_no_image_yet(self):
        os.environ["PATH"] = str(self.bin)
        folder = self.libc_program()
        code, _, err = self.build(folder)
        self.assertEqual(code, 101, err)
        self.assertIn("needs an image, and `cargo rattle` makes none for Windows yet", err)
        self.assertEqual([t for t in self.fake.tools() if t == "cc"], [])


REAL = os.environ.get("RATTLE_COMPILER")


def have_cc():
    return any((Path(d) / n).is_file() for d in os.environ.get("PATH", "").split(os.pathsep)
               if os.path.isabs(d) for n in ("cc", "gcc", "clang"))


@unittest.skipUnless(REAL and sys.platform.startswith("linux") and have_cc(),
                     "needs $RATTLE_COMPILER (a Linux package) and cc")
class RealCompiler(unittest.TestCase):
    """The real compiler and the real C compiler: getpid, then errno, at the dev level and at -O3."""

    def cargo(self, folder, *argv):
        return subprocess.run([sys.executable, str(SCRIPT), *argv], cwd=folder, capture_output=True,
                              text=True, encoding="utf-8")

    def make(self, tmp, name, source):
        self.assertEqual(self.cargo(tmp, "new", name).returncode, 0)
        (tmp / name / "src/main.rt").write_text(source, encoding="utf-8")
        return tmp / name

    def test_getpid_and_errno_run_at_both_levels(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            small = self.make(tmp, "tiny", 'unsafe extern "C" { fn getpid() -> i32; }\n'
                              'fn main() { let p = unsafe { getpid() }; println!("{}", p > 0); }\n')
            errno = self.make(tmp, "errno", 'unsafe extern "C" { fn __errno_location() -> *mut i32; '
                              'fn close(fd: i32) -> i32; }\nfn main() {\n'
                              '    let r = unsafe { close(-1) };\n    let e = unsafe { *__errno_location() };\n'
                              '    println!("{} {}", r, e);\n}\n')
            for folder, expected in ((small, "true\n"), (errno, "-1 9\n")):
                for level in ((), ("--release",)):
                    done = self.cargo(folder, "run", *level)
                    self.assertEqual((done.returncode, done.stdout), (0, expected), done.stderr)
                    self.assertIn("Linking `%s` with libc" % folder.name, done.stderr)
                    self.assertEqual(done.stderr.count("nothing was proved"), 1)


if __name__ == "__main__":
    unittest.main()
