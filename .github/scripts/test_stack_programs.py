# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""STACK_PROGRAMS: the programs that a script of stack/ asks test.sh or rattle.sh to build, and stack/programs.py,
which asks. The compilers are stand-ins that write down what they were asked to build.
"""
import importlib.util
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from test_stack_controls import rattle_sh_runs_here

STACK = Path(__file__).resolve().parents[2] / "stack"

# Each call is one line of $BUILT, with the unit separator after every argument. FAIL names a crate that does not build.
STAND_IN = """#!/bin/sh
printf '%s\\037' "$@" >> "$BUILT"
echo >> "$BUILT"
name=; out=
while [ $# -gt 0 ]; do
  case $1 in
    --crate-name) shift; name=$1 ;;
    -o|--output) shift; out=$1 ;;
    --codegen-output|--export-output) shift; : > "$1" ;;
  esac
  shift
done
if [ "$name" = "${FAIL:-}" ]; then echo "error: $name does not build" >&2; exit 1; fi
printf '#!/bin/sh\\nexit 0\\n' > "$out"
chmod +x "$out"
"""


def load_programs():
    spec = importlib.util.spec_from_file_location("stack_programs", STACK / "programs.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def stand_in(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(STAND_IN)
    path.chmod(path.stat().st_mode | stat.S_IEXEC)


class Asked(unittest.TestCase):
    """A tree with the scripts alone, a stand-in compiler and one source file."""

    scripts = ("test.sh", "reach.sh")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "stack").mkdir()
        for name in self.scripts:
            (self.root / "stack" / name).write_bytes((STACK / name).read_bytes())
        self.source = self.root / "with a space" / "form.rs"
        self.source.parent.mkdir()
        self.source.write_text("fn main() {}\n")
        self.log = self.root / "built"
        self.out = self.root / "out"

    def run_script(self, command, programs, **env):
        """The run, and each call of the stand-in as the list of its arguments."""
        self.log.write_text("")
        result = subprocess.run(
            command, capture_output=True, text=True,
            env=dict(os.environ, PATH=f"{self.root / 'bin'}{os.pathsep}{os.environ['PATH']}", BUILT=str(self.log),
                     STACK_OUT=str(self.out), STACK_BUILD_ONLY="1", STACK_PROGRAMS=programs, **env))
        return result, [line.split("\x1f")[:-1] for line in self.log.read_text().splitlines()]

    def line(self, name, *options, source=None):
        return "\t".join([name, str(source or self.source), *options])


@unittest.skipIf(sys.platform == "win32", "test.sh runs in bash with symbolic links")
class WhatTestShBuildsWhenAsked(Asked):
    def setUp(self):
        super().setUp()
        stand_in(self.root / "bin" / "rustc")

    def run_test_sh(self, *crates, programs, **env):
        return self.run_script(["bash", str(self.root / "stack" / "test.sh"), *crates], programs, **env)

    def of(self, calls, name):
        (call,) = [call for call in calls if str(self.out / "asked" / name) in call]
        return call

    def test_a_program_is_built_on_every_library_of_the_run_after_them(self):
        result, calls = self.run_test_sh("ui-web", programs=self.line("form"))
        self.assertEqual(result.returncode, 0, result.stderr)
        call = self.of(calls, "form")
        self.assertIs(call, calls[-1])
        self.assertEqual(call[-3:], [str(self.source), "-o", str(self.out / "asked" / "form")])
        self.assertEqual([call[at + 1].split("=")[0] for at, part in enumerate(call) if part == "--extern"],
                         ["ui", "ui_state", "json", "ui_web"])
        self.assertEqual(call[call.index("--crate-name") + 1], "form")
        self.assertEqual(call[:5], ["--edition", "2024", "-D", "warnings", "-L"])
        self.assertTrue(os.access(self.out / "asked" / "form", os.X_OK))

    def test_each_program_gets_its_own_options_and_the_flags_of_the_run(self):
        both = self.line("shop") + "\n" + self.line("shop_server", "--cfg", "rpc_server", "--remap-path-prefix=a b=c")
        result, calls = self.run_test_sh("server", programs=both, STACK_RUSTFLAGS="-C opt-level=3")
        self.assertEqual(result.returncode, 0, result.stderr)
        plain, with_options = self.of(calls, "shop"), self.of(calls, "shop_server")
        self.assertNotIn("--cfg", plain)
        at = with_options.index("--cfg")
        self.assertEqual(with_options[at:at + 3], ["--cfg", "rpc_server", "--remap-path-prefix=a b=c"])
        for call in (plain, with_options):
            at = call.index("-C")
            self.assertEqual(call[at:at + 2], ["-C", "opt-level=3"])

    def test_without_the_variable_no_program_is_asked_for(self):
        result, calls = self.run_test_sh("json", programs="")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(calls), 1)
        self.assertFalse((self.out / "asked").exists())

    def test_a_line_that_names_no_program_ends_the_run_before_anything_is_built(self):
        twice = self.line("form") + "\n" + self.line("form")
        for programs in (self.line("a-b"), self.line("9lives"), self.line("json"), twice):
            result, calls = self.run_test_sh("json", programs=programs)
            self.assertEqual(result.returncode, 2, programs)
            self.assertIn("is no name for a program", result.stderr)
            self.assertEqual(calls, [], programs)

    def test_a_program_may_have_the_name_of_a_crate_that_the_run_does_not_build(self):
        result, calls = self.run_test_sh("json", programs=self.line("app"))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.of(calls, "app")[-1], str(self.out / "asked" / "app"))
        result, calls = self.run_test_sh(programs=self.line("app"))
        self.assertEqual((result.returncode, calls), (2, []))

    def test_a_source_that_is_no_file_ends_the_run_before_anything_is_built(self):
        for programs in (self.line("form", source=self.root / "missing.rs"), "form"):
            result, calls = self.run_test_sh("json", programs=programs)
            self.assertEqual(result.returncode, 2, programs)
            self.assertIn("form has no source file", result.stderr)
            self.assertEqual(calls, [], programs)

    def test_a_program_that_does_not_build_fails_the_run(self):
        result, _ = self.run_test_sh("json", programs=self.line("form"), FAIL="form")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("form does not build", result.stderr)


@unittest.skipUnless(rattle_sh_runs_here(), "rattle.sh needs bash 4 and the realpath of GNU")
class WhatRattleShBuildsWhenAsked(Asked):
    scripts = ("test.sh", "reach.sh", "rattle.sh")

    def setUp(self):
        super().setUp()
        (self.root / "package" / "std").mkdir(parents=True)
        (self.root / "package" / "std" / "std.rti").write_text("")
        stand_in(self.root / "package" / "rattle")
        harness = self.root / "rattle" / "bazel" / "harness"
        harness.mkdir(parents=True)
        for name in ("plain.rt", "protocol.rt"):
            (harness / name).write_text("")

    def run_rattle_sh(self, *crates, programs, **env):
        return self.run_script(
            ["bash", str(self.root / "stack" / "rattle.sh"), str(self.root / "package"), *crates], programs, **env)

    def test_a_program_is_built_on_the_named_crates_and_what_they_use(self):
        result, calls = self.run_rattle_sh("ui-web", programs=self.line("form"))
        self.assertIn("  form: built", result.stdout)
        steps = [call for call in calls if call[call.index("--crate-name") + 1] == "form"]
        self.assertEqual([call[0] for call in steps], ["interface", "bodies", "object", "link"])
        self.assertEqual(calls[-4:], steps, "after the libraries")
        asked = self.out / "asked"
        self.assertIn(str(self.source), steps[0])
        self.assertEqual([Path(part).name for part in steps[0] if part.endswith(".rti") and "/lib/" in part],
                         ["ui_web.rti"])
        link = steps[-1]
        self.assertEqual(link[link.index("--output") + 1], str(asked / "form"))
        self.assertEqual([Path(part).name for part in link if "/lib/" in part],
                         ["ui.rts", "ui_state.rts", "json.rts", "ui_web.rts"])
        self.assertTrue(os.access(asked / "form", os.X_OK))
        self.assertNotIn("form:", "".join(line for line in result.stdout.splitlines() if line.startswith("ERROR")))

    def test_options_are_refused_before_anything_is_built(self):
        result, calls = self.run_rattle_sh("ui-web", programs=self.line("form", "--cfg", "rpc_server"))
        self.assertEqual(result.returncode, 2)
        self.assertIn("form has options (--cfg rpc_server), and Rattle takes none", result.stderr)
        self.assertEqual(calls, [])

    def test_a_line_that_names_no_program_ends_the_run_before_anything_is_built(self):
        result, calls = self.run_rattle_sh("ui-web", programs=self.line("json"))
        self.assertEqual(result.returncode, 2)
        self.assertIn("rattle.sh: STACK_PROGRAMS", result.stderr)
        self.assertEqual(calls, [])

    def test_a_program_that_does_not_build_is_an_error_of_the_run(self):
        result, _ = self.run_rattle_sh("json", programs=self.line("form"), FAIL="form")
        self.assertEqual(result.returncode, 1)
        self.assertIn("ERROR: form: the program that STACK_PROGRAMS asks for does not build: error: form does not",
                      result.stdout)


class WhatProgramsPyAsksFor(unittest.TestCase):
    def setUp(self):
        self.programs = load_programs()

    def built(self, *args, environ=None, **kwargs):
        """What build() gives, and the command and the environment of its one run."""
        with mock.patch.dict(os.environ, environ or {}), mock.patch.object(self.programs.subprocess, "run") as run:
            os.environ.pop("STACK_COMPILER", None) if environ is None else None
            given = self.programs.build(*args, **kwargs)
        (command, *_), options = run.call_args
        self.assertTrue(options["check"])
        return given, command, options["env"]

    def test_a_program_is_a_line_of_its_name_its_source_and_its_options(self):
        lines = self.programs.lines({"shop": "/x/server.rs", "shop_server": (Path("/x/server.rs"), "--cfg", "rpc_server")})
        self.assertEqual(lines, "shop\t/x/server.rs\nshop_server\t/x/server.rs\t--cfg\trpc_server")

    def test_a_part_that_would_break_the_line_is_refused(self):
        for options in (("a\tb",), ("a\nb",), ("",)):
            with self.assertRaises(ValueError):
                self.programs.lines({"form": ("/x/form.rs", *options)})

    @unittest.skipIf(sys.platform == "win32", "test.ps1 does not build STACK_PROGRAMS yet")
    def test_rustc_builds_unless_another_compiler_is_named(self):
        given, command, env = self.built("/out", ["ui-live"], {"form": "/x/form.rs"}, flags="-C opt-level=3")
        self.assertEqual(command, [str(STACK / "test.sh"), "ui-live"])
        self.assertEqual(given, {"form": Path("/out/asked/form")})
        self.assertEqual((env["STACK_OUT"], env["STACK_BUILD_ONLY"], env["STACK_PROGRAMS"], env["STACK_RUSTFLAGS"]),
                         ("/out", "1", "form\t/x/form.rs", "-C opt-level=3"))
        _, command, _ = self.built("/out", ["ui-live"], {}, environ={"STACK_COMPILER": "rustc"})
        self.assertEqual(command[0], str(STACK / "test.sh"))

    def test_the_folder_of_rattle_in_the_variable_makes_rattle_build(self):
        _, command, env = self.built("/out", ["ui-live"], {"form": "/x/form.rs"}, environ={"STACK_COMPILER": "/package"})
        self.assertEqual(command, [str(STACK / "rattle.sh"), "/package", "ui-live"])
        self.assertNotIn("STACK_RUSTFLAGS", env)

    @unittest.skipIf(sys.platform == "win32", "test.ps1 does not build STACK_PROGRAMS yet")
    def test_the_caller_can_name_the_compiler_whatever_the_variable_says(self):
        _, command, _ = self.built("/out", ["ui-web"], {}, compiler="rustc", environ={"STACK_COMPILER": "/package"})
        self.assertEqual(command[0], str(STACK / "test.sh"))

    def test_flags_of_rustc_are_refused_for_rattle(self):
        with self.assertRaises(SystemExit) as refused:
            self.built("/out", ["image"], {}, flags="-C opt-level=3", environ={"STACK_COMPILER": "/package"})
        self.assertIn("Rattle takes no flags of rustc", str(refused.exception))

    def test_windows_is_refused_until_its_script_builds_them(self):
        with mock.patch.object(self.programs.sys, "platform", "win32"), self.assertRaises(SystemExit) as refused:
            self.programs.command(compiler="rustc", crates=["image"])
        self.assertIn("test.ps1 does not build STACK_PROGRAMS yet", str(refused.exception))


if __name__ == "__main__":
    unittest.main()
