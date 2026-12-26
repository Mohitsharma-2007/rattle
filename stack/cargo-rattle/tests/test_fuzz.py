# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle fuzz`: generated inputs for the programs in `fuzz/fuzz_targets/`.

Three layers. The mutators, the shrinking, the loop (with a function in place of the program) and
the finding of targets are pure and run everywhere. The running uses a stand-in for the compiler,
a shell script named by `--compiler` that "builds" a target by making its text (Python code) an
executable, so it needs a POSIX shell. The last layer builds and fuzzes a real program, and runs
only when $RATTLE_COMPILER names a compiler package (the folder with `rattle` and `std/`, see
stack/rattle.sh).

Run: python3 -m unittest discover -s tests -v
"""

import os
import random
import stat
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

from test_cargo_rattle import _cwd, cargo_rattle, no_compiler_around, run_cargo_rattle

MANIFEST = '{"name": "tiny", "version": "0.1.0", "crates": {"tiny": {"path": ".", "deps": ["std"]}}}'


def write(folder, files):
    for name, text in files.items():
        path = Path(folder) / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(textwrap.dedent(text), encoding="utf-8")


SAMPLES = [b"", b"a", b"hello world", bytes(range(40)), b"\x00" * 100, b"GET / HTTP/1.1\r\n\r\n"]


class Targets(unittest.TestCase):
    def test_files_with_rt_and_rs_are_targets_in_name_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp).resolve()
            write(package, {"fuzz/fuzz_targets/zeta.rt": "", "fuzz/fuzz_targets/alpha.rs": "",
                            "fuzz/fuzz_targets/notes.txt": "", "fuzz/fuzz_targets/dir/main.rt": ""})
            self.assertEqual([n for n, _ in cargo_rattle.fuzz_targets(package)],
                             ["alpha", "zeta"])

    def test_no_folder_is_no_targets_and_two_with_one_name_are_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp).resolve()
            self.assertEqual(cargo_rattle.fuzz_targets(package), [])
            write(package, {"fuzz/fuzz_targets/a.rt": "", "fuzz/fuzz_targets/a.rs": ""})
            with self.assertRaises(SystemExit) as caught:
                cargo_rattle.fuzz_targets(package)
            self.assertIn("two fuzz targets are named `a`", str(caught.exception))


class Kinds(unittest.TestCase):
    def test_how_a_run_ended(self):
        kind = cargo_rattle.fuzz_kind
        self.assertEqual(kind(0), "ok")
        self.assertEqual(kind(132), "panic")
        self.assertEqual(kind(-4), "panic")
        self.assertEqual(kind(-11), "signal")
        self.assertEqual(kind(0xC0000005), "signal")  # a Windows access violation
        self.assertEqual(kind(1), "exit")
        self.assertEqual(kind(101), "exit")

    def test_what_has_to_stay_the_same_when_a_crash_shrinks(self):
        key = cargo_rattle.fuzz_crash_key
        self.assertEqual(key("panic", 132), key("panic", -4))
        self.assertNotEqual(key("signal", -11), key("signal", -6))
        self.assertEqual(key("timeout", 0), "timeout")
        self.assertIsNone(key("ok", 0))
        self.assertIsNone(key("exit", 1))


class Mutators(unittest.TestCase):
    def test_each_mutator_changes_the_input_nearly_every_time(self):
        rng = random.Random(7)
        data = b"0123456789abcdef" * 2
        for mutator in (cargo_rattle.mut_flip_bit, cargo_rattle.mut_change_byte,
                        cargo_rattle.mut_insert_bytes, cargo_rattle.mut_delete_bytes,
                        cargo_rattle.mut_interesting_integer):
            changed = sum(mutator(data, rng, 4096, SAMPLES) != data for _ in range(100))
            self.assertGreaterEqual(changed, 95, mutator.__name__)

    def test_a_mutator_leaves_an_input_it_cannot_change_alone(self):
        rng = random.Random(7)
        for mutator in (cargo_rattle.mut_flip_bit, cargo_rattle.mut_change_byte,
                        cargo_rattle.mut_delete_bytes, cargo_rattle.mut_copy_inside):
            self.assertEqual(mutator(b"", rng, 64, []), b"")

    def test_splice_and_copy_do_change_things_now_and_then(self):
        rng = random.Random(3)
        for mutator in (cargo_rattle.mut_splice, cargo_rattle.mut_copy_inside):
            data = b"0123456789abcdef"
            self.assertGreater(sum(mutator(data, rng, 4096, SAMPLES) != data
                                   for _ in range(100)), 20, mutator.__name__)

    def test_flip_bit_changes_exactly_one_bit_and_change_byte_exactly_one_byte(self):
        rng = random.Random(1)
        for _ in range(50):
            out = cargo_rattle.mut_flip_bit(b"\x55" * 8, rng, 64, [])
            self.assertEqual(sum(bin(a ^ b).count("1") for a, b in zip(out, b"\x55" * 8)), 1)
            out = cargo_rattle.mut_change_byte(b"\x55" * 8, rng, 64, [])
            self.assertEqual(sum(a != b for a, b in zip(out, b"\x55" * 8)), 1)

    def test_insert_and_delete_change_the_length_within_bounds(self):
        rng = random.Random(2)
        for _ in range(50):
            self.assertGreater(len(cargo_rattle.mut_insert_bytes(b"abc", rng, 64, [])), 3)
            self.assertLess(len(cargo_rattle.mut_delete_bytes(b"abcdefghij", rng, 64, [])), 10)
        self.assertEqual(cargo_rattle.mut_insert_bytes(b"abc", rng, 3, []), b"abc")  # no room

    def test_interesting_integers_write_known_values(self):
        rng = random.Random(5)
        seen = set()
        for _ in range(300):
            out = cargo_rattle.mut_interesting_integer(b"\x01" * 16, rng, 64, [])
            seen.add(out)
        self.assertTrue(any(b"\xff\xff\xff\xff" in o for o in seen))
        self.assertTrue(any(b"\x00\x80" in o or b"\x80\x00" in o for o in seen))

    def test_the_mutated_input_is_never_longer_than_max_len(self):
        rng = random.Random(11)
        data = b"x" * 20
        for _ in range(400):
            data = cargo_rattle.fuzz_mutate(data, SAMPLES, rng, 24)
            self.assertLessEqual(len(data), 24)

    def test_mutate_always_changes_the_input(self):
        rng = random.Random(13)
        for data in SAMPLES:
            for _ in range(100):
                self.assertNotEqual(cargo_rattle.fuzz_mutate(data, SAMPLES, rng, 4096), data)

    def test_one_seed_is_one_sequence_and_another_seed_is_another(self):
        def sequence(seed):
            rng, data, out = random.Random(seed), b"seed", []
            for _ in range(40):
                data = cargo_rattle.fuzz_mutate(data, SAMPLES, rng, 64)
                out.append(data)
            return out
        self.assertEqual(sequence(42), sequence(42))
        self.assertNotEqual(sequence(42), sequence(43))


class Shrinking(unittest.TestCase):
    def test_it_cuts_down_to_what_the_crash_needs(self):
        data = b"junk-junk-ABC-junk-junk"
        small = cargo_rattle.fuzz_shrink(data, lambda c: b"ABC" in c)
        self.assertEqual(small, b"ABC")

    def test_it_zeroes_the_bytes_that_do_not_matter(self):
        small = cargo_rattle.fuzz_shrink(b"\x01\x02\xff\x03", lambda c: len(c) == 4 and c[2] == 255)
        self.assertEqual(small, b"\x00\x00\xff\x00")

    def test_it_never_grows_and_gives_the_input_back_if_nothing_works(self):
        data = b"abcdef"
        self.assertEqual(cargo_rattle.fuzz_shrink(data, lambda c: c == data), data)
        for needle in (b"a", b"f", b"cd", b"abcdef", b""):
            small = cargo_rattle.fuzz_shrink(data, lambda c, n=needle: n in c)
            self.assertLessEqual(len(small), len(data))
            self.assertIn(needle, small)

    def test_it_asks_no_more_often_than_it_may(self):
        calls = []

        cargo_rattle.fuzz_shrink(b"x" * 500, lambda c: (calls.append(c), c.count(b'x') >= 499)[1], attempts=20)
        self.assertEqual(len(calls), 20)

    def test_a_crash_that_needs_the_empty_input_gets_it(self):
        self.assertEqual(cargo_rattle.fuzz_shrink(b"abc", lambda c: True), b"")


class Loop(unittest.TestCase):
    def loop(self, execute, seeds=(), seed=1, **kw):
        kept = []
        said = []
        found, count = cargo_rattle.fuzz_loop(execute, list(seeds), random.Random(seed),
                                              kw.pop("max_len", 64), say=said.append,
                                              keep=kept.append, **kw)
        return found, count, kept, said

    def test_it_stops_after_runs_executions(self):
        found, count, _, _ = self.loop(lambda d: ("ok", 0, "", ""), runs=25)
        self.assertEqual((found, count), (None, 25))

    def test_runs_zero_runs_only_the_seeds(self):
        seen = []
        self.loop(lambda d: (seen.append(d), ("ok", 0, "", ""))[1], seeds=[b"a", b"b"], runs=0)
        self.assertEqual(seen, [b"a", b"b"])

    def test_with_no_seed_it_starts_from_the_empty_input(self):
        seen = []
        self.loop(lambda d: (seen.append(d), ("ok", 0, "", ""))[1], runs=1)
        self.assertEqual(seen, [b""])

    def test_a_crash_stops_it_and_comes_back_with_its_input(self):
        found, count, _, _ = self.loop(
            lambda d: ("panic", 132, "", "boom") if b"\xff" in d else ("ok", 0, "", ""),
            runs=5000)
        self.assertIsNotNone(found)
        data, kind, status, text = found
        self.assertIn(b"\xff", data)
        self.assertEqual((kind, status, text), ("panic", 132, "boom"))
        self.assertLess(count, 5000)

    def test_a_crashing_seed_is_found_first(self):
        found, count, _, _ = self.loop(lambda d: ("signal", -11, "", ""), seeds=[b"x"])
        self.assertEqual((found[0], count), (b"x", 1))

    def test_the_same_seed_runs_the_same_inputs(self):
        def trace(seed):
            seen = []
            self.loop(lambda d: (seen.append(d), ("ok", 0, str(len(d) % 3), ""))[1],
                      seed=seed, runs=200)
            return seen
        self.assertEqual(trace(9), trace(9))
        self.assertNotEqual(trace(9), trace(10))

    def test_an_input_is_kept_only_for_a_new_ending_or_output(self):
        found, count, kept, _ = self.loop(lambda d: ("ok", 0, str(len(d) % 3), ""), runs=300)
        self.assertEqual(sorted(len(k) % 3 for k in kept), [0, 1, 2])
        _, _, kept, _ = self.loop(lambda d: ("exit", len(d) % 2, "", ""), runs=300)
        self.assertEqual(len(kept), 2)

    def test_the_corpus_has_a_limit(self):
        old = cargo_rattle._FUZZ_MOST_CORPUS
        cargo_rattle._FUZZ_MOST_CORPUS = 10
        self.addCleanup(setattr, cargo_rattle, "_FUZZ_MOST_CORPUS", old)
        _, _, kept, _ = self.loop(lambda d: ("ok", 0, d.hex(), ""), runs=200)
        self.assertEqual(len(kept), 10)

    def test_it_stops_at_the_time(self):
        now = [0.0]

        def execute(data):
            now[0] += 1
            return ("ok", 0, "", "")

        _, count, _, _ = self.loop(execute, until=10.5, clock=lambda: now[0])
        self.assertEqual(count, 11)


class LoopWithMarks(unittest.TestCase):
    """The loop with `marks`: each input here "runs" the marks that REACH gives for its length."""

    def loop(self, reach, statuses=lambda data: 0, seeds=(), runs=200):
        kept, said, last = [], [], [b""]

        def execute(data):
            last[0] = data
            return ("ok" if statuses(data) == 0 else "exit", statuses(data), str(data), "")

        cargo_rattle.fuzz_loop(execute, list(seeds), random.Random(3), 8, runs=runs,
                               say=said.append, keep=kept.append, marks=lambda: reach(last[0]))
        return kept, said

    def test_an_input_is_kept_for_a_new_mark_and_not_for_new_output(self):
        kept, said = self.loop(lambda data: {len(data) // 3})
        self.assertEqual(sorted(len(data) // 3 for data in kept), [0, 1, 2])
        self.assertIn("#1\tNEW\tcov: 1\tcorp: 1\tlen: 0", said)
        self.assertTrue(said[-1].startswith("#128\tpulse\tcov: 3\tcorp: 3"), said)

    def test_marks_that_other_inputs_had_together_are_not_new(self):
        reach = {b"a": {1}, b"b": {2}, b"c": {1, 2}, b"d": {1, 2, 3}}
        kept, _ = self.loop(lambda data: reach.get(data, set()), seeds=[b"a", b"b", b"c", b"d"], runs=0)
        self.assertEqual(kept, [b"a", b"b", b"d"])

    def test_a_new_status_is_kept_without_a_new_mark(self):
        kept, _ = self.loop(lambda data: {1}, statuses=len, seeds=[b"", b"a", b"b", b"cc"], runs=0)
        self.assertEqual(kept, [b"", b"a", b"cc"])


# The stand-in for `rattle build ... --output OUT ... app=TARGET,...`. The target's text is
# Python code, and "building" it makes it an executable that $FAKE_PYTHON runs. Python gets no marks, so
# these runs are black box; a target that is to be marked is Rattle, with the Python in NAME.py.
FAKE_COMPILER = """#!/bin/sh
[ "$1" = build ] || exit 2
out=""; target=""
while [ $# -gt 0 ]; do
  case "$1" in
    --output) out="$2"; shift ;;
    app=*) target="${1#app=}"; target="${target%%,*}" ;;
    tiny=*) crate="${1#tiny=}"; echo "${crate%%,*}" >> "$FAKE_LOG.crate" ;;
  esac
  shift
done
echo "build $target" >> "$FAKE_LOG"
if grep -q COMPILE_ERROR "$target"; then echo "error: the stand-in refuses this"; exit 1; fi
mkdir -p "$(dirname "$out")"
case "$target" in */marked/*) if grep -q REFUSE_MARKS "$target"; then echo "error: marks"; exit 1; fi ;; esac
if [ -f "${target%.rt}.py" ]; then target="${target%.rt}.py"; fi
{ echo "#!$FAKE_PYTHON"; cat "$target"; } > "$out"
chmod +x "$out"
"""

PANICS_ON_FF = """\
import os, sys
data = open(sys.argv[1], "rb").read()
open(os.environ["FAKE_LOG"], "a").write("run %d\\n" % len(data))
if len(data) >= 3 and b"\\xff" in data:
    sys.stderr.write("panicked: magic byte\\n")
    os._exit(132)
print(len(data) % 3)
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
        for key, value in (("FAKE_LOG", str(self.log)), ("FAKE_PYTHON", sys.executable)):
            os.environ[key] = value
            self.addCleanup(os.environ.pop, key, None)
        self.addCleanup(os.environ.update, dict(os.environ))
        os.environ.pop("RATTLE_COMPILER", None)

    def targets(self, **files):
        write(self.package, {"Rattle.json": MANIFEST, "src/lib.rt": "pub fn f() {}\n",
                             **{"fuzz/fuzz_targets/%s.rt" % n: t for n, t in files.items()}})

    def fuzz(self, *argv, compiler=True):
        extra = ["--compiler", str(self.compiler)] if compiler and argv[0] in ("run", "tmin") else []
        with _cwd(self.package):
            return run_cargo_rattle("fuzz", *argv, *extra)

    def artifacts(self, name):
        folder = self.package / "fuzz" / "artifacts" / name
        return sorted(folder.iterdir()) if folder.is_dir() else []

    def test_a_cycle_between_crates_is_refused_before_building(self):
        write(self.package, {
            "Rattle.json": '{"name": "tiny", "version": "0.1.0", "crates": {"a": {"path": ".", "deps": ["b"]}, "b": {"path": ".", "deps": ["a"]}}}',
            "src/lib.rt": "pub fn f() {}\n",
            "fuzz/fuzz_targets/one.rt": "fn main() {}\n"})
        code, out, err = self.fuzz("run", "one", "--no-coverage")
        self.assertEqual(code, 1, out + err)
        self.assertEqual(out, "")
        self.assertIn("the crates need each other in a circle: a -> b -> a", err)
        self.assertNotIn("Traceback", err)
        self.assertEqual(self.calls("build"), [])
        self.assertFalse((self.package / "target").exists())

    def test_list_names_the_targets_and_needs_no_compiler(self):
        self.targets(beta="", alpha="")
        code, out, err = self.fuzz("list", compiler=False)
        self.assertEqual((code, out), (0, "alpha\nbeta\n"), err)

    def test_a_crash_is_found_saved_replayable_and_ends_with_101(self):
        self.targets(magic=PANICS_ON_FF)
        code, out, err = self.fuzz("run", "magic", "--seed", "1", "--runs", "3000")
        self.assertEqual(code, 101, out + err)
        self.assertIn("INFO: Seed: 1", out)
        self.assertIn("the program panicked", out)
        self.assertIn("panicked: magic byte", out)
        saved = self.artifacts("magic")
        self.assertEqual(len(saved), 1, out)
        self.assertRegex(saved[0].name, r"^crash-[0-9a-f]{40}$")
        data = saved[0].read_bytes()
        self.assertTrue(len(data) >= 3 and b"\xff" in data)
        self.assertIn("cargo rattle fuzz run magic fuzz/artifacts/magic/" + saved[0].name, out)
        self.assertIn("cargo rattle fuzz tmin magic fuzz/artifacts/magic/" + saved[0].name, out)
        self.assertEqual(len(self.log.read_text().splitlines()) , len(self.calls("run")) + 1)
        # Replaying the saved file runs that input alone, and fails the same way.
        before = len(self.calls("run"))
        code, out, _ = self.fuzz("run", "magic", str(saved[0]))
        self.assertEqual(code, 101)
        self.assertEqual(len(self.calls("run")), before + 1)

    def calls(self, kind):
        return [c for c in self.log.read_text().splitlines() if c.startswith(kind + " ")]

    # what the compiler would make of GUIDED with its marks: a mark for each byte that is right
    GUIDED = "// the target\nfn main() {\n    tiny::check();\n}\n"
    MARKED = """\
import os, sys
data = open(sys.argv[1], "rb").read()
with open("ran.txt", "a") as ran:
    for number, right in enumerate((2, 5, 1, 6, 3)):
        ran.write("%d\\n" % number)
        if len(data) < 5 or data[number] // 32 != right:
            break
    else:
        ran.flush()  # os._exit does not
        sys.stderr.write("panicked at " + sys.argv[0].replace("marked.bin", "marked/target/src/deep.rt:3\\n"))
        os._exit(132)
"""

    def guided(self, target=GUIDED):
        self.targets(deep=target)
        write(self.package, {"fuzz/fuzz_targets/deep.py": self.MARKED,
                             "src/lib.rt": "pub fn check() {\n" + "    f();\n" * 9 + "}\nfn f() {}\n"})

    def test_a_run_is_guided_by_the_statements_that_an_input_reaches(self):
        self.guided()
        code, out, err = self.fuzz("run", "deep", "--seed", "1", "--runs", "4000")
        self.assertEqual(code, 101, out + err)
        self.assertIn("INFO: guided by coverage: 10 marks\n", out)
        self.assertIn("\tcov: 5\tcorp: 5\t", out)
        self.assertEqual(err, "")
        self.assertEqual([byte // 32 for byte in self.artifacts("deep")[0].read_bytes()[:5]], [2, 5, 1, 6, 3])
        # the message names the file of the package, not the copy
        self.assertIn("panicked at %s:3" % (self.package / "fuzz/fuzz_targets/deep.rt"), out)
        work = self.package / "target" / "rattle-fuzz" / "deep"
        self.assertEqual(self.calls("build"), ["build %s" % (work / "marked/target/src/deep.rt")])
        self.assertEqual(self.log.with_name("log.crate").read_text(),
                         "%s\n" % (work / "marked/crates/tiny/src/lib.rt"))
        marked = (work / "marked/target/src/deep.rt").read_text()
        self.assertIn("ran(0); tiny::check();", marked)
        self.assertIn('"{}\\n", mark + 9)', marked)  # after the nine of the library
        self.assertIn("ran(0); f();", (work / "marked/crates/tiny/src/lib.rt").read_text())
        self.assertEqual((work / "ran.txt").read_text(), "0\n1\n2\n3\n4\n")  # of the last run only
        # the package is as it was, and a replay runs the program without marks
        self.assertEqual((self.package / "fuzz/fuzz_targets/deep.rt").read_text(), self.GUIDED)
        self.log.write_text("")
        self.fuzz("run", "deep", str(self.artifacts("deep")[0]))
        self.assertEqual(self.calls("build"), ["build %s" % (self.package / "fuzz/fuzz_targets/deep.rt")])

    def test_no_coverage_builds_no_copy_and_finds_less(self):
        self.guided()
        code, out, err = self.fuzz("run", "deep", "--seed", "1", "--runs", "500", "--no-coverage")
        self.assertEqual((code, err), (0, ""), out)
        self.assertNotIn("cov", out)
        self.assertEqual(self.calls("build"), ["build %s" % (self.package / "fuzz/fuzz_targets/deep.rt")])

    def test_a_copy_that_does_not_build_is_said_so_and_the_target_runs_without(self):
        self.guided(self.GUIDED + "// REFUSE_MARKS\n")
        code, out, err = self.fuzz("run", "deep", "--seed", "1", "--runs", "20")
        self.assertEqual(code, 0, out + err)
        self.assertIn("this run does not see which code an input reaches", err)
        self.assertNotIn("cov", out)
        self.assertEqual(len(self.calls("build")), 2)

    def test_a_link_in_the_place_of_the_copy_is_refused_and_not_followed(self):
        self.guided()
        precious = self.package / "precious"
        write(precious, {"keep": "mine"})
        work = self.package / "target" / "rattle-fuzz" / "deep"
        work.mkdir(parents=True)
        (work / "marked").symlink_to(precious)
        code, _, err = self.fuzz("run", "deep", "--runs", "1")
        self.assertEqual(code, 1)
        self.assertIn("is a link", err)
        self.assertEqual((precious / "keep").read_text(), "mine")

    def test_the_same_seed_is_the_same_run(self):
        self.targets(magic=PANICS_ON_FF)
        self.fuzz("run", "magic", "--seed", "5", "--runs", "3000")
        first = self.calls("run")
        shutil_rmtree(self.package / "fuzz" / "artifacts")
        shutil_rmtree(self.package / "fuzz" / "corpus")
        self.log.write_text("")
        self.fuzz("run", "magic", "--seed", "5", "--runs", "3000")
        self.assertEqual(first, self.calls("run"))
        shutil_rmtree(self.package / "fuzz" / "artifacts")
        shutil_rmtree(self.package / "fuzz" / "corpus")
        self.log.write_text("")
        self.fuzz("run", "magic", "--seed", "6", "--runs", "3000")
        self.assertNotEqual(first, self.calls("run"))

    def test_a_clean_run_stops_at_runs_and_keeps_inputs_with_new_output(self):
        self.targets(quiet="import sys\nprint(len(open(sys.argv[1], 'rb').read()) % 3)\n")
        code, out, err = self.fuzz("run", "quiet", "--seed", "2", "--runs", "200")
        self.assertEqual(code, 0, out + err)
        self.assertIn("Done 200 runs", out)
        corpus = list((self.package / "fuzz" / "corpus" / "quiet").iterdir())
        self.assertEqual(sorted(len(f.read_bytes()) % 3 for f in corpus), [0, 1, 2])
        self.assertEqual(self.artifacts("quiet"), [])
        # A second run starts from the corpus.
        code, out, _ = self.fuzz("run", "quiet", "--seed", "2", "--runs", "0")
        self.assertIn("INFO: 3 seed inputs in fuzz/corpus/quiet", out)

    def test_an_ordinary_nonzero_exit_is_not_a_crash(self):
        self.targets(refuses="import sys\nsys.exit(1)\n")
        code, out, err = self.fuzz("run", "refuses", "--runs", "20", "--seed", "1")
        self.assertEqual(code, 0, out + err)

    def test_a_signal_is_a_crash(self):
        self.targets(segv="import os, signal\nos.kill(os.getpid(), signal.SIGSEGV)\n")
        code, out, _ = self.fuzz("run", "segv", "--runs", "5", "--seed", "1")
        self.assertEqual(code, 101)
        self.assertIn("killed (status -11)", out)
        self.assertEqual(len(self.artifacts("segv")), 1)

    def test_a_hang_is_a_timeout_and_is_saved_as_one(self):
        self.targets(hang="import time\ntime.sleep(60)\n")
        code, out, _ = self.fuzz("run", "hang", "--runs", "5", "--seed", "1", "--timeout", "0.3")
        self.assertEqual(code, 101)
        self.assertIn("ran too long", out)
        self.assertRegex(self.artifacts("hang")[0].name, r"^timeout-[0-9a-f]{40}$")

    def test_max_total_time_ends_a_run(self):
        self.targets(quiet="print(1)\n")
        code, out, _ = self.fuzz("run", "quiet", "--max-total-time", "0.5", "--seed", "1")
        self.assertEqual(code, 0)
        self.assertIn("Done ", out)

    def test_max_len_limits_the_inputs(self):
        self.targets(longest="import os, sys\nopen(os.environ['FAKE_LOG'], 'a').write('run %d\\n' "
                             "% len(open(sys.argv[1], 'rb').read()))\n")
        self.fuzz("run", "longest", "--max-len", "5", "--runs", "300", "--seed", "1")
        sizes = [int(c.split()[1]) for c in self.calls("run")]
        self.assertGreater(len(sizes), 100)
        self.assertLessEqual(max(sizes), 5)

    def test_tmin_shrinks_a_crash_and_keeps_the_way_it_crashes(self):
        self.targets(magic=PANICS_ON_FF)
        big = self.package / "big"
        big.write_bytes(b"junk junk junk \xff more junk junk")
        code, out, err = self.fuzz("tmin", "magic", str(big))
        self.assertEqual(code, 0, out + err)
        saved = self.artifacts("magic")
        self.assertEqual(len(saved), 1)
        self.assertTrue(saved[0].name.startswith("minimized-from-"))
        self.assertEqual(saved[0].read_bytes(), b"\xff\x00\x00")
        self.assertIn("Minimized from 31 to 3 bytes (panic)", out)

    def test_tmin_refuses_an_input_that_does_not_crash(self):
        self.targets(magic=PANICS_ON_FF)
        fine = self.package / "fine"
        fine.write_bytes(b"abc")
        code, _, err = self.fuzz("tmin", "magic", str(fine))
        self.assertEqual(code, 1)
        self.assertIn("does not crash", err)
        self.assertEqual(self.artifacts("magic"), [])

    def test_no_compiler_is_a_refusal_before_anything_is_written(self):
        self.targets(magic=PANICS_ON_FF)
        with no_compiler_around():
            code, _, err = self.fuzz("run", "magic", compiler=False)
        self.assertEqual(code, 1)
        self.assertIn("no Rattle compiler found to build the fuzz target `magic`:", err)
        self.assertFalse((self.package / "fuzz" / "corpus").exists())

    def test_an_unknown_target_a_build_error_and_bad_options(self):
        self.targets(bad="COMPILE_ERROR\n")
        code, _, err = self.fuzz("run", "nothing")
        self.assertEqual(code, 1)
        self.assertIn("no fuzz target named `nothing`", err)
        self.assertIn("found: bad", err)
        code, out, _ = self.fuzz("run", "bad")
        self.assertEqual(code, 101)
        self.assertIn("the stand-in refuses this", out)
        for flag, value in (("--max-len", "0"), ("--timeout", "0"), ("--runs", "-1")):
            code, _, err = self.fuzz("run", "bad", flag, value)
            self.assertEqual(code, 1, flag)

    def test_outside_a_package_is_a_refusal(self):
        with tempfile.TemporaryDirectory() as tmp, _cwd(Path(tmp).resolve()):
            code, _, err = run_cargo_rattle("fuzz", "list")
        self.assertEqual(code, 1)
        self.assertIn("fuzz targets belong to a package", err)


def shutil_rmtree(path):
    import shutil
    shutil.rmtree(path, ignore_errors=True)


REAL = os.environ.get("RATTLE_COMPILER")


@unittest.skipUnless(REAL and sys.platform != "win32",
                     "set RATTLE_COMPILER to a compiler package (rattle and std/) to run these")
class WithTheRealCompiler(unittest.TestCase):
    """A real build, a real crash found by mutation, and a real shrinking."""

    TARGET = """\
        fn main() {
            let path = std::env::args().nth(1).unwrap();
            let data = std::fs::read(path).unwrap();
            if data.len() >= 3 && data[0] == 255 {
                tiny::boom();
            }
        }
        """

    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.package = Path(self._dir.name).resolve() / "tiny"
        write(self.package, {
            "Rattle.json": MANIFEST,
            "src/lib.rt": "pub fn boom() {\n    assert_eq!(1 + 1, 3);\n}\n",
            "fuzz/fuzz_targets/magic.rt": self.TARGET})

    def fuzz(self, *argv):
        with _cwd(self.package):
            return run_cargo_rattle("fuzz", *argv, "--compiler", REAL)

    def test_a_panic_behind_a_magic_byte_is_found_and_shrunk(self):
        code, out, err = self.fuzz("run", "magic", "--seed", "1", "--runs", "3000")
        self.assertEqual(code, 101, out + err)
        self.assertIn("the program panicked", out)
        saved = sorted((self.package / "fuzz" / "artifacts" / "magic").iterdir())
        self.assertEqual(len(saved), 1)
        self.assertEqual(saved[0].read_bytes()[0], 255)
        code, out, err = self.fuzz("tmin", "magic", str(saved[0]))
        self.assertEqual(code, 0, out + err)
        small = [f for f in (self.package / "fuzz" / "artifacts" / "magic").iterdir()
                 if f.name.startswith("minimized-from-")]
        self.assertEqual(small[0].read_bytes(), b"\xff\x00\x00")

    def test_coverage_leads_to_a_panic_behind_five_conditions(self):
        """Each condition holds for one byte value in eight, so all five for one input in 32768."""
        body = 'panic!("five right bytes");'
        for at, right in reversed(list(enumerate((2, 5, 1, 6, 3)))):
            body = "if data[%d] / 32 == %d {\n%s\n}" % (at, right, body)
        write(self.package, {
            "src/lib.rt": "pub fn check(data: &[u8]) {\nif data.len() < 5 {\nreturn;\n}\n%s\n}\n" % body,
            "fuzz/fuzz_targets/deep.rt": self.TARGET.replace("tiny::boom();", "").replace(
                "if data.len()", "tiny::check(&data);\n            if data.len()")})
        code, out, err = self.fuzz("run", "deep", "--seed", "1", "--runs", "8000")
        self.assertEqual(code, 101, out + err)
        self.assertIn("INFO: guided by coverage: ", out)
        saved = sorted((self.package / "fuzz" / "artifacts" / "deep").iterdir())
        self.assertEqual([byte // 32 for byte in saved[0].read_bytes()[:5]], [2, 5, 1, 6, 3])
        # the program without marks panics on that input as well
        code, out, err = self.fuzz("run", "deep", str(saved[0]))
        self.assertEqual(code, 101, out + err)
        self.assertNotIn("guided", out)


if __name__ == "__main__":
    unittest.main()
