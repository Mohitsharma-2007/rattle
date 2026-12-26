# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle bench`: the programs in `benches/`, timed as criterion does.

Three layers. The statistics (the time and its interval, the outliers, the change against the
last run, the words of the verdict, the saved samples) and the finding of the bench targets are
pure and run everywhere. The running uses a stand-in for the compiler, a shell script named by
`--compiler`, so it needs a POSIX shell. The last layer builds and times a real program, and
runs only when $RATTLE_COMPILER names a compiler package (the folder with `rattle` and `std/`,
see stack/rattle.sh).

Run: python3 -m unittest discover -s tests -v
"""

import json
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


def spread(center, count=20, step=0.001):
    """`count` times around `center`, a little apart, like the runs of one program."""
    return [center * (1 + step * (i - count // 2)) for i in range(count)]


class Targets(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.package = Path(self._dir.name).resolve() / "tiny"

    def names(self):
        return [(n, f.relative_to(self.package).as_posix())
                for n, f in cargo_rattle.bench_targets(self.package)]

    def test_no_benches_folder_is_no_targets(self):
        write(self.package, {"Rattle.json": MANIFEST})
        self.assertEqual(self.names(), [])

    def test_a_file_and_a_folder_with_main_are_targets_in_name_order(self):
        write(self.package, {"benches/zeta.rt": "", "benches/alpha/main.rs": "",
                             "benches/alpha/helper.rt": "", "benches/mid.rs": "",
                             "benches/notes.txt": "", "benches/empty/readme.md": ""})
        self.assertEqual(self.names(), [("alpha", "benches/alpha/main.rs"),
                                        ("mid", "benches/mid.rs"),
                                        ("zeta", "benches/zeta.rt")])

    def test_two_targets_with_one_name_are_refused(self):
        write(self.package, {"benches/a.rt": "", "benches/a/main.rt": ""})
        with self.assertRaises(SystemExit) as caught:
            cargo_rattle.bench_targets(self.package)
        self.assertIn("two bench targets are named `a`", str(caught.exception))


class Statistics(unittest.TestCase):
    def test_the_time_uses_the_unit_that_keeps_the_number_between_1_and_1000(self):
        f = cargo_rattle.format_time
        self.assertEqual(f(12.5), "12.500 ns")
        self.assertEqual(f(2_509_400), "2.5094 ms")
        self.assertEqual(f(999), "999.00 ns")
        self.assertEqual(f(1_000), "1.0000 \u00b5s")
        self.assertEqual(f(1_000, micro="u"), "1.0000 us")
        self.assertEqual(f(1.2345e9), "1.2345 s")
        self.assertEqual(f(123_456_789), "123.46 ms")
        self.assertEqual(f(0.5), "0.5000 ns")

    def test_the_interval_holds_the_mean_and_shrinks_with_less_spread(self):
        wide = cargo_rattle.bench_estimate(spread(1e8, step=0.05))
        narrow = cargo_rattle.bench_estimate(spread(1e8, step=0.001))
        for low, mean, high in (wide, narrow):
            self.assertLessEqual(low, mean)
            self.assertLessEqual(mean, high)
        self.assertGreater(wide[2] - wide[0], narrow[2] - narrow[0])
        self.assertEqual(cargo_rattle.bench_estimate([5.0] * 12), (5.0, 5.0, 5.0))

    def test_the_estimate_is_the_same_every_time(self):
        samples = spread(3e7, step=0.03)
        self.assertEqual(cargo_rattle.bench_estimate(samples),
                         cargo_rattle.bench_estimate(samples))

    def test_outliers_are_counted_by_tukeys_fences_and_none_in_even_data(self):
        counts = cargo_rattle.bench_outliers(spread(100, count=20, step=0.01))
        self.assertEqual(sum(counts.values()), 0)
        base = [100.0 + i for i in range(20)]
        counts = cargo_rattle.bench_outliers(base + [1000.0, 124.0 + 5, 2.0])
        self.assertEqual(counts["high severe"], 1)
        self.assertEqual(counts["low severe"], 1)
        self.assertEqual(counts["low mild"] + counts["high mild"], counts["high mild"])

    def test_a_mild_outlier_is_between_the_fences(self):
        base = [100.0 + i for i in range(20)]  # q1 104.75, q3 114.25, iqr 9.5
        counts = cargo_rattle.bench_outliers(base + [135.0])  # q3 + 1.5 iqr is 128.5
        self.assertEqual((counts["high mild"], counts["high severe"]), (1, 0))

    def test_a_slower_run_is_a_regression_and_a_faster_one_an_improvement(self):
        old = spread(100e6, step=0.002)
        for factor, words in ((1.5, "Performance has regressed."),
                              (0.5, "Performance has improved.")):
            new = spread(100e6 * factor, step=0.002)
            low, change, high, p = cargo_rattle.bench_change(new, old)
            self.assertAlmostEqual(change, factor - 1, delta=0.01)
            self.assertLess(low, change)
            self.assertLess(change, high)
            self.assertLess(p, 0.05)
            self.assertEqual(cargo_rattle.bench_verdict(low, high, p), words)

    def test_the_same_program_twice_is_no_change(self):
        a = spread(100e6, step=0.01)
        b = list(reversed(a))
        low, change, high, p = cargo_rattle.bench_change(a, b)
        self.assertEqual(change, 0)
        self.assertGreaterEqual(p, 0.05)
        self.assertEqual(cargo_rattle.bench_verdict(low, high, p),
                         "No change in performance detected.")

    def test_a_small_but_certain_change_is_within_the_noise_threshold(self):
        old = spread(100e6, step=0.0005)
        new = spread(101e6, step=0.0005)
        low, change, high, p = cargo_rattle.bench_change(new, old)
        self.assertLess(p, 0.05)
        self.assertEqual(cargo_rattle.bench_verdict(low, high, p), "Change within noise threshold.")

    def test_the_words_of_the_verdict_by_the_rules(self):
        v = cargo_rattle.bench_verdict
        self.assertEqual(v(0.05, 0.09, 0.50), "No change in performance detected.")
        self.assertEqual(v(0.05, 0.09, 0.01), "Performance has regressed.")
        self.assertEqual(v(-0.09, -0.05, 0.01), "Performance has improved.")
        self.assertEqual(v(-0.01, 0.09, 0.01), "Change within noise threshold.")
        self.assertEqual(v(-0.01, 0.01, 0.01), "Change within noise threshold.")

    def test_a_change_below_the_measured_noise_is_no_regression(self):
        self.assertEqual(cargo_rattle.bench_verdict(0.05, 0.09, 0.01, noise=0.06),
                         "Change within noise threshold.")
        self.assertEqual(cargo_rattle.bench_verdict(-0.09, -0.05, 0.01, noise=0.06),
                         "Change within noise threshold.")
        self.assertEqual(cargo_rattle.bench_verdict(0.07, 0.09, 0.01, noise=0.06),
                         "Performance has regressed.")

    def test_the_noise_is_the_spread_of_the_means_of_five_parts_in_time_order(self):
        steps = [98.0, 99.0, 100.0, 101.0, 102.0]
        slow_drift = [x for x in steps for _ in range(4)]
        # the variance of the five means is 2.5, that of their mean 0.5, and two runs have two
        self.assertAlmostEqual(cargo_rattle.bench_noise(slow_drift), 2.776 * 1.0 / 100)
        quiet = [100.0] * 20
        self.assertEqual(cargo_rattle.bench_noise(quiet), 0)
        self.assertAlmostEqual(cargo_rattle.bench_noise(quiet, slow_drift),
                               2.776 * 0.5 ** 0.5 / 100)
        self.assertAlmostEqual(cargo_rattle.bench_noise(slow_drift, quiet),
                               2.776 * 0.5 ** 0.5 / 100)
        mixed = [98.0, 99.0, 101.0, 102.0] * 5  # spread as wide, and no part differs from another
        self.assertEqual(cargo_rattle.bench_noise(mixed), 0)

    def test_the_noise_of_a_run_of_any_length_uses_every_sample(self):
        self.assertGreater(cargo_rattle.bench_noise([100.0] * 12 + [200.0]), 0)
        self.assertGreater(cargo_rattle.bench_noise([200.0] + [100.0] * 12), 0)
        self.assertGreater(cargo_rattle.bench_noise([100.0, 110.0]), 0)

    def test_drift_makes_a_false_regression_only_without_the_measured_noise(self):
        """One program timed on a machine whose speed wanders: how often is a change claimed?"""
        rng = random.Random(7)

        def run(speed):
            samples = []
            for _ in range(20):
                speed = 0.9 * speed + rng.gauss(0, 0.02)
                samples.append(100 * (1 + speed + rng.gauss(0, 0.005)))
            return samples, speed

        fixed = measured = 0
        speed = 0.0
        for _ in range(60):
            old, speed = run(speed)
            new, speed = run(speed)
            low, _, high, p = cargo_rattle.bench_change(new, old)
            for noise in (cargo_rattle._BENCH_NOISE,
                          max(cargo_rattle._BENCH_NOISE, cargo_rattle.bench_noise(new, old))):
                claimed = cargo_rattle.bench_verdict(low, high, p, noise).startswith("Performance")
                if noise == cargo_rattle._BENCH_NOISE:
                    fixed += claimed
                else:
                    measured += claimed
        self.assertGreater(fixed, 20)
        self.assertLess(measured * 5, fixed)

    def test_the_t_of_samples_with_no_spread_is_infinite_when_they_differ(self):
        self.assertEqual(cargo_rattle._t([1.0, 1.0], [1.0, 1.0]), 0.0)
        self.assertEqual(cargo_rattle._t([2.0, 2.0], [1.0, 1.0]), float("inf"))
        self.assertEqual(cargo_rattle._t([1.0, 1.0], [2.0, 2.0]), float("-inf"))


class Reports(unittest.TestCase):
    def test_a_first_run_has_the_time_line_and_no_change(self):
        lines = cargo_rattle.bench_report("fib", spread(12.5e6, step=0.002), None, micro="u")
        self.assertEqual(len(lines), 2)
        self.assertRegex(lines[0], r"^fib {21}time:   \[12\.\d+ ms 12\.\d+ ms 12\.\d+ ms\]$")
        self.assertRegex(lines[1], r"^ {24}noise:  2\.\d\d% \(this run: 2\.\d\d%; at least 2%\)$")

    def test_a_later_run_adds_the_change_and_the_verdict(self):
        lines = cargo_rattle.bench_report("fib", spread(20e6, step=0.002),
                                          spread(10e6, step=0.002))
        self.assertEqual(len(lines), 4)
        self.assertRegex(lines[1], r"^ {24}noise:  \d\.\d\d% \(this run and the last: ")
        self.assertRegex(lines[2], r"^ {24}change: \[\+\d+\.\d+% \+\d+\.\d+% \+\d+\.\d+%\] "
                                   r"\(p = 0\.00 < 0\.05\)$")
        self.assertEqual(lines[3], " " * 24 + "Performance has regressed.")

    def test_the_noise_shown_is_the_largest_of_the_three_and_decides_the_verdict(self):
        old, new = spread(100e6, step=0.0005), spread(110e6, step=0.0005)
        lines = cargo_rattle.bench_report("x", new, old)
        self.assertIn("noise:  2.00% (", lines[1])
        self.assertEqual(lines[3].strip(), "Performance has regressed.")
        lines = cargo_rattle.bench_report("x", new, old, seen=[0.12, 0.31, 0.01])
        self.assertIn("noise:  31.00% (", lines[1])
        self.assertIn("; the same program before: 31.00%; at least 2%)", lines[1])
        self.assertEqual(lines[3].strip(), "Change within noise threshold.")

    def test_the_noise_measured_in_the_samples_decides_the_verdict(self):
        old = [90e6, 95e6, 100e6, 105e6, 110e6]
        old = [x for x in old for _ in range(4)]  # slower and slower
        lines = cargo_rattle.bench_report("x", [x * 1.12 for x in old], old)
        self.assertRegex(lines[1], r"noise:  14\.\d\d% \(this run and the last: 14\.\d\d%; at least")
        self.assertIn("(p = 0.00 < 0.05)", lines[2])
        self.assertEqual(lines[3].strip(), "Change within noise threshold.")

    def test_a_difference_of_one_program_is_called_noise_and_never_a_change(self):
        lines = cargo_rattle.bench_report("x", spread(200e6), spread(100e6), same_program=True)
        self.assertEqual(lines[3].strip(), "The program is the same as in the last run: "
                                           "this difference is noise.")

    def test_a_long_name_has_its_own_line(self):
        name = "a_name_that_is_longer_than_the_column"
        lines = cargo_rattle.bench_report(name, spread(1e6), None)
        self.assertEqual(lines[0], name)
        self.assertTrue(lines[1].startswith(" " * 24 + "time:"))

    def test_outliers_are_listed_after_the_rest(self):
        samples = [100.0 + i for i in range(20)] + [135.0, 1000.0]
        lines = cargo_rattle.bench_report("x", samples, None)
        self.assertEqual(lines[2], "Found 2 outliers among 22 measurements (9.09%)")
        self.assertEqual(lines[3:], ["  1 (4.55%) high mild", "  1 (4.55%) high severe"])


class Saved(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.path = Path(self._dir.name) / "a" / "b" / "fib.json"

    def test_samples_survive_a_round_trip_and_the_file_has_lf_ends(self):
        cargo_rattle.write_saved_run(self.path, "fib", [1500.4, 2500.0, 3000.0], "ab", [0, 0.25])
        self.assertEqual(cargo_rattle.read_saved_run(self.path),
                         ({"samples": [1500.0, 2500.0, 3000.0], "program": "ab",
                           "seen": [0, 0.25]}, None))
        data = self.path.read_bytes()
        self.assertNotIn(b"\r", data)
        self.assertEqual(json.loads(data)["bench"], "fib")

    def test_no_file_is_no_samples_and_no_complaint(self):
        self.assertEqual(cargo_rattle.read_saved_run(self.path), (None, None))

    def test_a_file_of_an_earlier_version_is_read_without_program_and_differences(self):
        self.path.parent.mkdir(parents=True)
        self.path.write_text('{"format": 1, "samples_ns": [1, 2]}', encoding="utf-8")
        self.assertEqual(cargo_rattle.read_saved_run(self.path),
                         ({"samples": [1.0, 2.0], "program": None, "seen": []}, None))

    def test_a_file_that_cannot_be_used_says_why(self):
        self.path.parent.mkdir(parents=True)
        for text in ("{", "[]", '{"format": 2, "samples_ns": [1, 2]}',
                     '{"format": 1, "samples_ns": [1]}', '{"format": 1, "samples_ns": [1, "x"]}',
                     '{"format": 1, "samples_ns": [1, -5]}', '{"format": 1, "samples_ns": [1, NaN]}',
                     '{"format": 1, "samples_ns": [1, 2], "program_sha256": 3}',
                     '{"format": 1, "samples_ns": [1, 2], "same_program_differences": 3}',
                     '{"format": 1, "samples_ns": [1, 2], "same_program_differences": [-1]}'):
            self.path.write_text(text, encoding="utf-8")
            saved, why = cargo_rattle.read_saved_run(self.path)
            self.assertIsNone(saved, text)
            self.assertTrue(why, text)


class Packing(unittest.TestCase):
    def test_the_folder_that_bench_writes_into_is_not_packed_but_a_file_named_target_is(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve()
            write(folder, {"target/rattle-bench/x.json": "{}", "src/target/lib.rt": ""})
            skip = cargo_rattle._skip
            self.assertTrue(skip(folder / "target" / "rattle-bench" / "x.json", folder))
            self.assertFalse(skip(folder / "src" / "target" / "lib.rt", folder))
            (folder / "docs").mkdir()
            (folder / "target.txt").write_text("")
            self.assertFalse(skip(folder / "target.txt", folder))


# The stand-in for `rattle build ... --output OUT ... app=BENCH,...`. The benchmark's text says
# what happens: `COMPILE_ERROR` fails the build, `PANIC` makes a program that ends with the
# status of a panic (132), `FAIL` one that ends with 1. Each run of a program writes a line
# and its working folder into $FAKE_LOG and takes about 5 ms.
FAKE_COMPILER = """#!/bin/sh
[ "$1" = build ] || exit 2
all="$*"; out=""; bench=""
while [ $# -gt 0 ]; do
  case "$1" in
    --output) out="$2"; shift ;;
    app=*) bench="${1#app=}"; bench="${bench%%,*}" ;;
  esac
  shift
done
echo "build $bench" >> "$FAKE_LOG"
echo "$all" >> "$FAKE_LOG.args"
if grep -q COMPILE_ERROR "$bench"; then echo "error: the stand-in refuses this"; exit 1; fi
status=0
grep -q PANIC "$bench" && status=132
grep -q FAIL "$bench" && status=1
mkdir -p "$(dirname "$out")"
printf '#!/bin/sh\\necho "run %s" >> "$FAKE_LOG"\\npwd >> "$FAKE_LOG.cwd"\\necho "chatter on stdout"\\necho "chatter on stderr" >&2\\nsleep 0.005\\nexit %s\\n' "$bench" "$status" > "$out"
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
        self.addCleanup(os.environ.update, dict(os.environ))
        os.environ.pop("RATTLE_COMPILER", None)

    def benches(self, **files):
        write(self.package, {"Rattle.json": MANIFEST, "src/lib.rt": "pub fn f() {}\n",
                             **{"benches/%s.rt" % n: t for n, t in files.items()}})

    def bench(self, *argv, compiler=True):
        extra = ["--compiler", str(self.compiler)] if compiler else []
        with _cwd(self.package):
            return run_cargo_rattle("bench", "--warm-up-time", "0", *extra, *argv)

    def calls(self, kind):
        return [c for c in self.log.read_text().splitlines() if c.startswith(kind + " ")]

    def saved(self, name):
        return self.package / "target" / "rattle-bench" / (name + ".json")

    def test_a_benchmark_is_built_warmed_up_timed_and_reported(self):
        self.benches(fib="fn main() {}\n")
        code, out, err = self.bench("--sample-size", "10")
        self.assertEqual(code, 0, out + err)
        self.assertIn("     Running benches/fib.rt\n", out)
        self.assertIn("Benchmarking fib: Warming up for 0 s (one run)", out)
        self.assertIn("Benchmarking fib: Collecting 10 samples (one run of the program each)", out)
        self.assertRegex(out, r"fib {21}time:   \[\d+\.\d+ ms \d+\.\d+ ms \d+\.\d+ ms\]")
        self.assertNotIn("change:", out)
        self.assertNotIn("chatter", out + err)
        self.assertEqual(len(self.calls("build")), 1)
        self.assertEqual(len(self.calls("run")), 11)  # one warm-up run and ten samples
        samples = json.loads(self.saved("fib").read_text())["samples_ns"]
        self.assertEqual(len(samples), 10)
        self.assertTrue(all(s >= 4_000_000 for s in samples), samples)  # the 5 ms sleep

    def test_the_second_run_shows_the_change_against_the_first(self):
        self.benches(fib="fn main() {}\n")
        self.bench("--sample-size", "10")
        code, out, err = self.bench("--sample-size", "10")
        self.assertEqual(code, 0, out + err)
        self.assertRegex(out, r" {24}change: \[[-+]\d+\.\d+% [-+]\d+\.\d+% [-+]\d+\.\d+%\] \(p = ")
        self.assertIn("The program is the same as in the last run: this difference is noise.", out)

    def test_differences_of_one_program_are_kept_and_count_as_noise_after_a_change(self):
        self.benches(fib="fn main() {}\n")
        self.bench("--sample-size", "10")
        first = json.loads(self.saved("fib").read_text())
        self.assertEqual(first["same_program_differences"], [])
        for _ in range(6):
            _, out, _ = self.bench("--sample-size", "10")
        again = json.loads(self.saved("fib").read_text())
        self.assertEqual(again["program_sha256"], first["program_sha256"])
        self.assertEqual(len(again["same_program_differences"]), 5)  # the last five
        again["same_program_differences"] = [50.0]
        self.saved("fib").write_text(json.dumps(again))
        # another program: ten times slower
        fake = (self.compiler / "rattle").read_text().replace("sleep 0.005", "sleep 0.05")
        (self.compiler / "rattle").write_text(fake)
        code, out, err = self.bench("--sample-size", "10")
        self.assertEqual(code, 0, out + err)
        self.assertNotIn("The program is the same", out)
        self.assertIn("the same program before: 5000.00%", out)
        self.assertNotIn("Performance has", out)
        changed = json.loads(self.saved("fib").read_text())
        self.assertNotEqual(changed["program_sha256"], first["program_sha256"])
        self.assertEqual(changed["same_program_differences"], [50.0])

    def test_saved_slow_samples_make_this_run_an_improvement(self):
        self.benches(fib="fn main() {}\n")
        cargo_rattle.write_saved_run(self.saved("fib"), "fib", spread(500e9, step=0.002), "", [])
        code, out, _ = self.bench("--sample-size", "10")
        self.assertEqual(code, 0, out)
        self.assertIn("Performance has improved.", out)
        saved, _ = cargo_rattle.read_saved_run(self.saved("fib"))
        self.assertLess(max(saved["samples"]), 100e9)  # this run replaced them (seconds, on however busy a machine)

    def test_saved_samples_that_cannot_be_read_are_said_so_and_replaced(self):
        self.benches(fib="fn main() {}\n")
        self.saved("fib").parent.mkdir(parents=True)
        self.saved("fib").write_text("not json")
        code, out, err = self.bench("--sample-size", "10")
        self.assertEqual(code, 0, out + err)
        self.assertIn("the saved samples", err)
        self.assertIn("unusable", err)
        self.assertNotIn("change:", out)
        self.assertEqual(cargo_rattle.read_saved_run(self.saved("fib"))[1], None)

    def test_the_program_runs_in_the_package_folder_and_builds_with_every_crate(self):
        self.benches(fib="fn main() {}\n")
        self.bench("--sample-size", "10")
        self.assertEqual(set(Path(self.log.with_name("log.cwd")).read_text().split()),
                         {str(self.package)})
        args = Path(str(self.log) + ".args").read_text().split()
        self.assertIn("--unproved", args)
        self.assertTrue(any(a.startswith("app=") and a.endswith(",core,std,tiny") for a in args))
        self.assertTrue(any(a.startswith("tiny=%s," % (self.package / "src" / "lib.rt"))
                            for a in args))

    def test_a_cycle_between_crates_is_refused_before_building(self):
        write(self.package, {
            "Rattle.json": '{"name": "tiny", "version": "0.1.0", "crates": {"a": {"path": ".", "deps": ["b"]}, "b": {"path": ".", "deps": ["a"]}}}',
            "src/lib.rt": "pub fn f() {}\n",
            "benches/fib.rt": "fn main() {}\n"})
        code, out, err = self.bench("--no-run")
        self.assertEqual(code, 1, out + err)
        self.assertEqual(out, "")
        self.assertIn("the crates need each other in a circle: a -> b -> a", err)
        self.assertNotIn("Traceback", err)
        self.assertEqual(self.calls("build"), [])
        self.assertFalse((self.package / "target").exists())

    def test_no_run_builds_and_never_runs_nor_saves(self):
        self.benches(fib="fn main() {}\n", sort="fn main() {}\n")
        code, out, _ = self.bench("--no-run")
        self.assertEqual(code, 0, out)
        self.assertIn("  Executable benches/fib.rt (%s)" % (
            self.package / "target" / "rattle-bench" / "fib.bin"), out)
        self.assertIn("  Executable benches/sort.rt (", out)
        self.assertEqual((len(self.calls("build")), len(self.calls("run"))), (2, 0))
        self.assertFalse(self.saved("fib").exists())

    def test_no_run_still_fails_when_a_benchmark_does_not_compile(self):
        self.benches(fib="COMPILE_ERROR\n")
        code, out, err = self.bench("--no-run")
        self.assertEqual(code, 101)
        self.assertIn("the benchmark did not compile", out)
        self.assertIn("error: the stand-in refuses this", out)
        self.assertIn("benchmark `fib` failed", err)

    def test_bench_and_the_filter_pick_the_benchmarks(self):
        self.benches(fib="fn main() {}\n", fibers="fn main() {}\n", sort="fn main() {}\n")
        code, out, _ = self.bench("--no-run", "fib")
        self.assertEqual((code, len(self.calls("build"))), (0, 2), out)
        self.log.write_text("")
        code, out, _ = self.bench("--no-run", "--bench", "so*", "--bench", "fib")
        self.assertEqual((code, len(self.calls("build"))), (0, 2), out)
        self.log.write_text("")
        code, out, _ = self.bench("--no-run", "--bench", "fib*", "fibers")
        self.assertEqual((code, len(self.calls("build"))), (0, 1), out)

    def test_a_bench_target_that_does_not_exist_is_refused_with_the_ones_that_do(self):
        self.benches(fib="fn main() {}\n")
        code, out, err = self.bench("--bench", "nope")
        self.assertEqual(code, 1)
        self.assertIn("no bench target named `nope`", err)
        self.assertIn("(found: fib)", err)
        self.assertEqual(self.calls("build"), [])

    def test_a_filter_that_matches_nothing_says_so_and_builds_nothing(self):
        self.benches(fib="fn main() {}\n")
        code, out, _ = self.bench("zzz")
        self.assertEqual(code, 0)
        self.assertIn("no benchmarks in", out)
        self.assertIn("match 'zzz'", out)
        self.assertEqual(self.calls("build"), [])

    def test_a_package_without_benches_says_so_and_needs_no_compiler(self):
        self.benches()
        code, out, err = self.bench(compiler=False)
        self.assertEqual(code, 0, err)
        self.assertIn("no benchmarks in", out)

    def test_without_a_compiler_it_is_refused_before_any_output_even_with_no_run(self):
        self.benches(fib="fn main() {}\n")
        for extra in ([], ["--no-run"]):
            with no_compiler_around():
                code, out, err = self.bench(*extra, compiler=False)
            self.assertEqual(code, 1)
            self.assertIn("no Rattle compiler found to build 1 benchmark:", err)
            self.assertEqual(out, "")
        self.assertEqual(self.calls("build"), [])

    def test_a_dependency_outside_the_package_and_the_compiler_is_refused(self):
        write(self.package, {"Rattle.json": MANIFEST.replace('"std"', '"serde"'),
                             "src/lib.rt": "", "benches/a.rt": "fn main() {}\n"})
        code, out, err = self.bench()
        self.assertEqual(code, 1)
        self.assertIn("depends on serde", err)

    def test_outside_a_package_it_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp, _cwd(Path(tmp).resolve()):
            code, _, err = run_cargo_rattle("bench")
        self.assertEqual(code, 1)
        self.assertIn("benchmarks belong to a package", err)

    def test_the_numbers_it_cannot_use_are_refused(self):
        self.benches(fib="fn main() {}\n")
        for argv, words in ((["--sample-size", "9"], "at least 10"),
                            (["--warm-up-time", "-1"], "cannot be negative")):
            code, out, err = self.bench(*argv)
            self.assertEqual((code, out), (1, ""), argv)
            self.assertIn(words, err)

    def test_a_program_that_fails_is_reported_with_its_status_and_stops_the_run(self):
        self.benches(a="FAIL\n", b="fn main() {}\n")
        code, out, err = self.bench("--sample-size", "10")
        self.assertEqual(code, 101)
        self.assertIn("---- benches/a.rt ----\nthe benchmark ended (status 1)", out)
        self.assertIn("chatter on stderr", out)
        self.assertIn("benchmark `a` failed", err)
        self.assertNotIn("time:", out)
        self.assertEqual(len(self.calls("build")), 1)  # b is not even built
        self.assertFalse(self.saved("a").exists())

    def test_a_panic_is_called_a_panic(self):
        self.benches(a="PANIC\n")
        code, out, _ = self.bench("--sample-size", "10")
        self.assertEqual(code, 101)
        self.assertIn("the benchmark panicked (status 132)", out)

    def test_a_program_that_never_ends_is_stopped(self):
        self.benches(a="fn main() {}\n")
        old = cargo_rattle._BENCH_RUN_SECONDS
        cargo_rattle._BENCH_RUN_SECONDS = 0.01
        self.addCleanup(setattr, cargo_rattle, "_BENCH_RUN_SECONDS", old)
        (self.compiler / "rattle").write_text(FAKE_COMPILER.replace("sleep 0.005", "sleep 5"))
        code, out, _ = self.bench("--sample-size", "10")
        self.assertEqual(code, 101)
        self.assertIn("the benchmark ran for more than", out)


REAL = os.environ.get("RATTLE_COMPILER")


@unittest.skipUnless(REAL and sys.platform != "win32",
                     "set RATTLE_COMPILER to a compiler package (rattle and std/) to run these")
class WithTheRealCompiler(unittest.TestCase):
    """A real build and a real timing of a program that uses the package's library."""

    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        self.package = Path(self._dir.name).resolve() / "tiny"
        write(self.package, {
            "Rattle.json": MANIFEST,
            "src/lib.rt": "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n",
            "benches/sum.rt": """\
                fn main() {
                    let mut total: u32 = 0;
                    let mut i: u32 = 0;
                    while i < 1000 {
                        total = tiny::add(total, i);
                        i = i + 1;
                    }
                    assert_eq!(total, 499500);
                }
                """})

    def bench(self, *argv):
        with _cwd(self.package):
            return run_cargo_rattle("bench", "--compiler", REAL, "--sample-size", "10",
                                    "--warm-up-time", "0", *argv)

    def test_a_program_is_built_with_the_library_and_timed_and_compared(self):
        code, out, err = self.bench()
        self.assertEqual(code, 0, out + err)
        self.assertRegex(out, r"sum {21}time:   \[")
        self.assertTrue((self.package / "target" / "rattle-bench" / "sum.json").is_file())
        code, out, err = self.bench()
        self.assertEqual(code, 0, out + err)
        self.assertIn("change:", out)
        # two builds of one source are one file, so what differs is noise and is called that
        self.assertIn("The program is the same as in the last run: this difference is noise.", out)
        source = self.package / "benches" / "sum.rt"
        source.write_text(source.read_text().replace("i < 1000", "i < 2000")
                          .replace("499500", "1999000"))
        code, out, err = self.bench()
        self.assertEqual(code, 0, out + err)
        self.assertIn("; the same program before: ", out)
        self.assertNotIn("The program is the same", out)

    def test_a_wrong_program_fails_and_exits_101(self):
        (self.package / "benches" / "sum.rt").write_text(
            "fn main() {\n    assert_eq!(tiny::add(1, 1), 3);\n}\n")
        code, out, _ = self.bench()
        self.assertEqual(code, 101)
        self.assertIn("the benchmark panicked", out)
        self.assertNotIn("time:", out)


if __name__ == "__main__":
    unittest.main()
