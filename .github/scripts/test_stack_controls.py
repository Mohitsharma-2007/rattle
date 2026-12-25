"""The shortcuts of stack/controls.py: what stack/test.sh rebuilds for one control.

A control plants one bug, and the test run that must catch it rebuilds only the
crates the bug can reach. These tests pin that choice down with a stand-in for
rustc that only writes down what it was asked to build.
"""
import importlib.util
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

STACK = Path(__file__).resolve().parents[2] / "stack"
FAKE_RUSTC = """#!/bin/sh
# Writes down "KIND crate_name" and an output file that does nothing.
kind=bin; name=; out=
while [ $# -gt 0 ]; do
  case $1 in
    --test) kind=test ;;
    --crate-type) shift; [ "$1" = rlib ] && kind=rlib ;;
    --crate-name) shift; name=$1 ;;
    -o) shift; out=$1 ;;
  esac
  shift
done
echo "$kind $name" >> "$BUILT"
printf '#!/bin/sh\\nexit 0\\n' > "$out"
chmod +x "$out"
"""

FAKE_RATTLE = """#!/bin/sh
# Writes down "STEP crate_name" (with " tests" for a build of the tests), and each output file, empty.
step=$1; shift; name=; tests=; program=
while [ $# -gt 0 ]; do
  case $1 in
    --tests) tests=" tests" ;;
    --crate-name) shift; name=$1 ;;
    --output) shift; : > "$1"; program=$1 ;;
    --codegen-output|--export-output) shift; : > "$1" ;;
  esac
  shift
done
echo "$step $name$tests" >> "$BUILT"
# (a program of tests that is never started: the list of tests is empty)
[ "$step" != link ] || chmod +x "$program"
"""


def rattle_sh_runs_here():
    """rattle.sh needs bash 4 and the realpath of GNU."""
    bash = shutil.which("bash")
    said = subprocess.run([bash, "--version"], capture_output=True, text=True).stdout if bash else ""
    version = re.search(r"version (\d+)\.", said)
    return (bool(version) and int(version[1]) >= 4
            and subprocess.run(["realpath", "-m", "/x/y"], capture_output=True).returncode == 0)


def load_controls():
    spec = importlib.util.spec_from_file_location("stack_controls", STACK / "controls.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def crate_graph():
    """{folder: (crate name, [dependency crate names])}, as test.sh lists them."""
    text = (STACK / "test.sh").read_text()
    return {folder: (name, [d for d in deps.split(",") if d])
            for folder, name, deps in re.findall(r'^  "([^:"]+):([^:"]+):([^"]*)"$', text, re.M)}


def reach(graph, folder):
    """The folders whose code a crate is built from: itself and its dependencies."""
    by_name = {name: f for f, (name, _) in graph.items()}
    seen, todo = set(), [folder]
    while todo:
        f = todo.pop()
        if f not in seen:
            seen.add(f)
            todo += [by_name[d] for d in graph[f][1]]
    return seen


CONTROLS_PER_PART = 300


class EveryControlIsReachable(unittest.TestCase):
    def test_each_control_changes_a_crate_that_its_test_is_built_from(self):
        graph = crate_graph()
        for crate, path, *_ in load_controls().CONTROLS:
            self.assertIn(crate, graph, f"{path}: {crate} is not a crate of test.sh")
            self.assertIn(path.split("/")[0], reach(graph, crate),
                          f"{path} changes code that the tests of {crate} are not built from")


@unittest.skipIf(sys.platform == "win32", "test.sh runs in bash with symbolic links")
class WhatTestShBuilds(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        (root / "bin").mkdir()
        rustc = root / "bin" / "rustc"
        rustc.write_text(FAKE_RUSTC)
        rustc.chmod(rustc.stat().st_mode | stat.S_IEXEC)
        # Only the scripts: they do not look at the sources, the stand-in does not either.
        (root / "stack").mkdir()
        for name in ("test.sh", "reach.sh"):
            (root / "stack" / name).write_bytes((STACK / name).read_bytes())
        self.root = root
        self.log = root / "built"

    def run_test_sh(self, *args, out="out", **env):
        self.log.write_text("")
        result = subprocess.run(
            ["bash", str(self.root / "stack" / "test.sh"), *args], capture_output=True, text=True,
            env=dict(os.environ, PATH=f"{self.root / 'bin'}{os.pathsep}{os.environ['PATH']}",
                     BUILT=str(self.log), STACK_OUT=str(self.root / out), **env))
        built = [tuple(line.split()) for line in self.log.read_text().splitlines()]
        return result, built

    def clean_build(self):
        result, built = self.run_test_sh(out="clean", STACK_BUILD_ONLY="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual({kind for kind, _ in built}, {"rlib"}, "a clean build runs no tests")
        return {name for _, name in built}

    def test_only_the_named_crates_and_what_they_use_are_built(self):
        result, built = self.run_test_sh("ui-state", "http")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(built, [("rlib", "ui"), ("rlib", "ui_state"), ("test", "ui_state"),
                                 ("rlib", "http"), ("test", "http")])

    def test_all_crates_are_built_and_tested_without_names(self):
        result, built = self.run_test_sh()
        self.assertEqual(result.returncode, 0, result.stderr)
        graph = crate_graph()
        self.assertEqual({n for k, n in built if k == "rlib"}, {name for name, _ in graph.values()})
        self.assertEqual({n for k, n in built if k == "test"}, {name for name, _ in graph.values()})

    def test_only_the_changed_crate_and_what_uses_it_are_rebuilt(self):
        self.clean_build()
        # session uses crypto and server, and server uses http: a change in http
        # reaches session through server, and crypto is taken from the clean build.
        result, built = self.run_test_sh("session", STACK_REUSE=str(self.root / "clean"), STACK_DIRTY="http")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(built, [("rlib", "http"), ("rlib", "server"), ("rlib", "session"), ("test", "session")])
        self.assertTrue((self.root / "out" / "libcrypto.rlib").is_symlink())
        self.assertFalse((self.root / "out" / "libhttp.rlib").is_symlink())

    def test_a_named_crate_that_the_change_cannot_reach_is_an_error_not_a_pass(self):
        self.clean_build()
        result, built = self.run_test_sh("server", STACK_REUSE=str(self.root / "clean"), STACK_DIRTY="json")
        self.assertEqual(result.returncode, 2)
        self.assertIn("does not reach server", result.stderr)
        self.assertNotIn(("test", "server"), built)

    def test_a_reuse_without_a_changed_folder_is_an_error_for_the_named_crate(self):
        self.clean_build()
        result, built = self.run_test_sh("http", STACK_REUSE=str(self.root / "clean"))
        self.assertEqual(result.returncode, 2)
        self.assertNotIn(("test", "http"), built)


@unittest.skipUnless(rattle_sh_runs_here(), "rattle.sh needs bash 4 and the realpath of GNU")
class WhatRattleShBuilds(unittest.TestCase):
    """What rattle.sh builds with a clean build to take from: the same choice as test.sh makes."""

    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "package" / "std").mkdir(parents=True)
        (root / "package" / "std" / "std.rti").write_text("")
        rattle = root / "package" / "rattle"
        rattle.write_text(FAKE_RATTLE)
        rattle.chmod(rattle.stat().st_mode | stat.S_IEXEC)
        # Only the scripts and the harness: the stand-in does not look at the sources.
        (root / "stack").mkdir()
        for name in ("test.sh", "reach.sh", "rattle.sh"):
            (root / "stack" / name).write_bytes((STACK / name).read_bytes())
        harness = root / "rattle" / "bazel" / "harness"
        harness.mkdir(parents=True)
        for name in ("plain.rt", "protocol.rt"):
            (harness / name).write_text("")
        cls.root = root
        # One clean build for every test: no test changes it.
        cls.clean = root / "clean"
        cls.clean_run = cls.run_rattle_sh(out=cls.clean, STACK_BUILD_ONLY="1")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name) / "out"

    @classmethod
    def run_rattle_sh(cls, *args, out, **env):
        """The run, what the stand-in was asked for as [(step, crate)], and the crates whose library it built."""
        log = cls.root / "built"
        log.write_text("")
        result = subprocess.run(
            ["bash", str(cls.root / "stack" / "rattle.sh"), str(cls.root / "package"), *args],
            capture_output=True, text=True, env=dict(os.environ, BUILT=str(log), STACK_OUT=str(out), **env))
        asked = [tuple(line.split(" ", 1)) for line in log.read_text().splitlines()]
        return result, asked, [name for step, name in asked if step == "object" and " " not in name
                               and not name.endswith(("_tests", "_main"))]

    def from_the_clean_build(self, *args, clean=None, **env):
        return self.run_rattle_sh(*args, out=self.out, STACK_REUSE=str(clean or self.clean), **env)

    def test_without_a_clean_build_every_library_is_built_and_the_named_crate_is_tested(self):
        result, asked, libraries = self.run_rattle_sh("http", out=self.out)
        self.assertEqual(set(libraries), {name for name, _ in crate_graph().values()})
        self.assertIn(("object", "http tests"), asked)
        self.assertIn(("link", "http_tests"), asked)
        self.assertNotIn(("object", "server tests"), asked)

    def test_a_clean_build_is_what_the_stand_in_compiler_lets_it_be(self):
        # The stand-in builds everything, also what rattle.sh lists as not building: the verdict names each
        # such line, and that is all it has to say against this clean build.
        result, asked, libraries = self.clean_run
        self.assertEqual(set(libraries), {name for name, _ in crate_graph().values()})
        self.assertEqual({step for step, _ in asked}, {"interface", "bodies", "object"},
                         "a clean build builds no tests and links no program")
        said = result.stdout
        self.assertIn("== results", said)
        self.assertNotIn("== tests\n== programs\n  ", said)
        for line in re.findall(r"^ERROR: .*$", said, re.M):
            self.assertIn("listed in KNOWN_LIBRARY", line)

    def test_only_the_changed_crate_and_what_the_named_crate_uses_of_it_are_rebuilt(self):
        # session uses crypto and server, and server uses http: a change in http reaches session through
        # server, crypto is taken from the clean build, and what else uses http is not built at all.
        result, asked, libraries = self.from_the_clean_build("session", STACK_DIRTY="http")
        self.assertNotEqual(result.returncode, 2, result.stderr)
        self.assertEqual(libraries, ["http", "server", "session"])
        self.assertIn(("link", "session_tests"), asked)
        lib = self.out / "lib"
        self.assertTrue((lib / "crypto.rti").is_symlink())
        self.assertEqual((lib / "crypto.rts").resolve(), (self.clean / "lib" / "crypto.rto").resolve())
        self.assertFalse((lib / "http.rti").is_symlink())
        self.assertEqual((self.out / "log" / "crypto.lib").read_text(), "ok\n")

    def test_a_named_crate_that_the_change_cannot_reach_is_an_error_not_a_pass(self):
        result, asked, _ = self.from_the_clean_build("server", STACK_DIRTY="json")
        self.assertEqual(result.returncode, 2)
        self.assertIn("does not reach server", result.stderr)
        self.assertNotIn(("object", "server tests"), asked)

    def test_a_reuse_without_a_changed_folder_is_an_error_for_the_named_crate(self):
        result, asked, _ = self.from_the_clean_build("http")
        self.assertEqual(result.returncode, 2)
        self.assertNotIn(("object", "http tests"), asked)

    def test_a_folder_that_holds_no_clean_build_is_an_error(self):
        (self.out.parent / "empty" / "lib").mkdir(parents=True)
        for folder in ("empty", "missing"):
            result, asked, _ = self.from_the_clean_build("http", clean=self.out.parent / folder, STACK_DIRTY="http")
            self.assertEqual(result.returncode, 2, folder)
            self.assertIn("holds no clean build", result.stderr)
            self.assertNotIn(("link", "http_tests"), asked)

    def test_the_links_to_a_clean_build_hold_when_its_path_is_not_absolute(self):
        # (from stack/, where the script goes before it looks at a path, as it does for the package)
        _, _, libraries = self.from_the_clean_build("http", clean="../clean", STACK_DIRTY="http")
        self.assertEqual(libraries, ["http"])
        self.assertEqual((self.out / "lib" / "json.rts").resolve(), (self.clean / "lib" / "json.rto").resolve())

    def test_a_library_that_the_clean_build_could_not_build_is_as_it_was_there(self):
        clean = self.out.parent / "clean"
        shutil.copytree(self.clean, clean, symlinks=True)
        # as if json had not built: what uses it was blocked there, and is blocked here
        (clean / "log" / "json.lib").write_text("failed\n")
        (clean / "log" / "json.lib.log").write_text("error: no\n")
        for found in (clean / "lib").glob("json.*"):
            found.unlink()
        result, _, libraries = self.from_the_clean_build("http", clean=clean, STACK_DIRTY="http")
        self.assertEqual(libraries, ["http"])
        self.assertIn("ERROR: json: the library does not build and is not listed: error: no", result.stdout)
        self.assertEqual(result.returncode, 1)

    def test_a_clean_build_and_a_build_from_one_are_not_asked_for_at_once(self):
        result, asked, _ = self.from_the_clean_build(STACK_BUILD_ONLY="1")
        self.assertEqual(result.returncode, 2)
        self.assertEqual(asked, [])


class Parts(unittest.TestCase):
    def test_the_parts_of_a_run_are_all_of_it_and_no_control_is_in_two(self):
        module = load_controls()
        controls = module.CONTROLS
        for parts in range(1, 8):
            seen = [c for part in range(1, parts + 1) for c in module.shard(controls, part, parts)]
            self.assertEqual(sorted(map(id, seen)), sorted(map(id, controls)), f"{parts} parts")

    def test_a_part_that_cannot_be_run_is_an_error_not_an_empty_run(self):
        for value in ("0/2", "3/2", "1/0", "x", "2", "1/2/3", ""):
            result = subprocess.run([sys.executable, "-B", str(STACK / "controls.py"), "--shard", value],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 2, f"--shard {value!r}: {result.stdout}{result.stderr}")
        result = subprocess.run([sys.executable, "-B", str(STACK / "controls.py"), "--shard"],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)

    def test_the_workflow_runs_every_part_through_one_key_of_a_matrix(self):
        workflow = (STACK.parent / ".github" / "workflows" / "antt.yml").read_text()
        job = re.search(r"^  stack:\n(.*?)^  \w", workflow, re.M | re.S).group(1)
        # job-total counts every job of the matrix, so a second key would make parts of it.
        keys = re.search(r"^      matrix:\n((?:        .*\n)+)", job, re.M).group(1)
        self.assertEqual(re.findall(r"^        (\w+):", keys, re.M), ["part"], keys)
        self.assertIn('--shard "$(( ${{ strategy.job-index }} + 1 ))/${{ strategy.job-total }}"', job)
        self.assertIn("fail-fast: false", job)

    def test_the_matrix_has_a_part_for_every_300_controls(self):
        # 580 controls on one runner ran out of the job's 15 minutes on three PRs
        # (#748). After that PR's rebuild shortcut a part of 300 takes about 3
        # minutes; past it, add a part to the matrix before the job times out.
        # The matrix comes from stack_scope.py, which makes one part for every
        # PER_PART controls in scope, so it grows with the list by itself.
        workflow = (STACK.parent / ".github" / "workflows" / "antt.yml").read_text()
        job = re.search(r"^  stack:\n(.*?)^  \w", workflow, re.M | re.S).group(1)
        self.assertIn("part: ${{ fromJSON(needs.changes.outputs.stack_parts) }}", job)
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        import stack_scope
        self.assertLessEqual(stack_scope.PER_PART, CONTROLS_PER_PART)
        count = len(load_controls().CONTROLS)
        for n in (1, count, 2 * count + 7):
            self.assertGreaterEqual(len(stack_scope.parts(n)), -(-n // CONTROLS_PER_PART), n)


class RunPassesTheChangedFolder(unittest.TestCase):
    def test_a_control_rebuilds_from_its_changed_folder_and_the_clean_build(self):
        module = load_controls()
        seen = {}

        def fake_output(command, env):
            seen.update(command=command, env=env)
            return ""

        with tempfile.TemporaryDirectory() as work:
            (Path(work) / "ui" / "src").mkdir(parents=True)
            (Path(work) / "ui" / "src" / "diff.rs").write_text("let a = 1;")
            module.output_of = fake_output
            module.run(("ui-server", "ui/src/diff.rs", "a = 1", "a = 2", "a_test"), work, "/clean")
            self.assertEqual(Path(work, "ui", "src", "diff.rs").read_text(), "let a = 1;")
        self.assertEqual(seen["command"][1:], ["ui-server"])
        self.assertEqual(seen["env"]["STACK_DIRTY"], "ui")
        self.assertEqual(seen["env"]["STACK_REUSE"], "/clean")


class StopsTestsThatRunAway(unittest.TestCase):
    """The program that runs away is a child of the command, as a test program is one of test.sh."""

    def child(self, code):
        return ["sh", "-c", '"$0" -c "$1"; echo after', sys.executable, code]

    def stopped_by(self, code, **limits):
        module = load_controls()
        try:
            module.output_of(self.child(code), dict(os.environ), **limits)
        except (module.TooMuchMemory, subprocess.TimeoutExpired) as stopped:
            return type(stopped).__name__

    def test_what_both_streams_say_comes_back(self):
        code = "import sys; print('said'); print('warned', file=sys.stderr)"
        log = load_controls().output_of(self.child(code), dict(os.environ))
        self.assertEqual(log, "said\nafter\nwarned\n")

    def test_a_program_that_fills_the_memory_is_stopped(self):
        code = "import time; held = b'x' * (200 << 20); time.sleep(60)"
        self.assertEqual(self.stopped_by(code, most_memory=100 << 20, most_seconds=30), "TooMuchMemory")

    def test_a_program_that_takes_too_long_is_stopped_with_what_it_started(self):
        with tempfile.TemporaryDirectory() as work:
            ended = Path(work, "ended")
            code = "import time; time.sleep(20); open(%r, 'w')" % str(ended)
            self.assertEqual(self.stopped_by(code, most_seconds=2), "TimeoutExpired")
            # A child that lives on holds the pipes open, so output_of comes back only after it.
            self.assertFalse(ended.exists())

    def test_the_control_that_ran_away_is_named_and_its_change_undone(self):
        module = load_controls()

        def fills(command, env):
            raise module.TooMuchMemory()

        module.output_of = fills
        with tempfile.TemporaryDirectory() as work:
            source = Path(work, "a.rs")
            source.write_text("let a = 1;")
            said = module.run(("ui", "a.rs", "a = 1", "a = 2", "a_test"), work, "/clean")
            self.assertEqual(source.read_text(), "let a = 1;")
        self.assertEqual(said, "errored: a program of the tests took more than 3 GB of memory")


if __name__ == "__main__":
    unittest.main()
