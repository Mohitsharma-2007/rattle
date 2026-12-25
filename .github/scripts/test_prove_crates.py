"""prove_crates.py calls a crate passed only when a machine proved it at the commit that was asked for."""
import contextlib
import io
import json
import os
import re
import subprocess
import tempfile
import time
import unittest
import unittest.mock
from pathlib import Path

import prove_crates as P

WORKFLOWS = Path(__file__).resolve().parents[1] / "workflows"
ONE, TWO = "1" * 40, "2" * 40


def passed(*crates):
    return {crate: {"state": P.PASSED, "why": "", "seconds": 61, "megabytes": 5120, "log": ""} for crate in crates}


class Asked(unittest.TestCase):
    def test_a_comma_starts_another_machine(self):
        self.assertEqual(P.machines(" compiler/cli compiler/cli/rattle,compiler/typeck "),
                         [["compiler/cli", "compiler/cli/rattle"], ["compiler/typeck"]])

    def test_what_is_no_list_of_crates_is_refused(self):
        for text in ("", " ", "a,", "a,,b", "/a", "../a", "a/", "a;b", "$(a)", "-a", "//a", "a:b", "a a", "a,a", "A",
                     ",".join("abcdefghi")):
            with self.assertRaises(ValueError, msg=text):
                P.machines(text)

    def test_only_a_full_id_names_a_commit(self):
        self.assertEqual(P.full_id(ONE), ONE)
        for text in ("", "main", ONE[:39], ONE + "\n", "--all"):
            with self.assertRaises(ValueError, msg=text):
                P.full_id(text)


class Plan(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        origin, clone = Path(folder.name, "origin"), Path(folder.name, "clone")

        def git(where, *args):
            return subprocess.run(["git", "-C", str(where), "-c", "user.name=t", "-c", "user.email=t@example.com",
                                   "-c", "commit.gpgsign=false", *args], check=True, capture_output=True, text=True).stdout.strip()

        origin.mkdir()
        git(origin, "init", "-q", "-b", "main")
        git(origin, "config", "uploadpack.allowAnySHA1InWant", "true")
        git(origin, "config", "uploadpack.allowFilter", "true")
        for name in ("rattle/compiler/cli/BUILD.bazel", "rattle/compiler/cli/rattle/BUILD.bazel", "rattle/docs/a.md"):
            Path(origin, name).parent.mkdir(parents=True, exist_ok=True)
            Path(origin, name).write_text("")
        git(origin, "add", "-A")
        git(origin, "commit", "-qm", "ours")
        self.ours = git(origin, "rev-parse", "HEAD")
        git(origin, "commit", "-qm", "a fork's", "--allow-empty")
        self.forks = git(origin, "rev-parse", "HEAD")
        git(origin, "update-ref", "refs/pull/1/head", self.forks)
        git(origin, "reset", "-q", "--hard", self.ours)
        git(folder.name, "clone", "-q", f"file://{origin}", str(clone))
        here = os.getcwd()
        self.addCleanup(os.chdir, here)
        os.chdir(clone)

    def test_each_machine_has_a_name_and_its_crates(self):
        self.assertEqual(P.plan(self.ours, "compiler/cli/rattle, compiler/cli", P.MAIN),
                         [{"name": "compiler-cli-rattle", "crates": "compiler/cli/rattle"},
                          {"name": "compiler-cli", "crates": "compiler/cli"}])

    def test_a_folder_that_is_no_crate_of_the_commit_is_refused(self):
        for crate in ("docs", "compiler/typeck"):
            with self.assertRaisesRegex(ValueError, "is no crate at"):
                P.plan(self.ours, f"compiler/cli {crate}", P.MAIN)

    def test_a_forks_commit_never_runs_on_main(self):
        """What it leaves in main's cache would be read by the runs of every branch."""
        with self.assertRaisesRegex(ValueError, "on no branch of this repository"):
            P.plan(self.forks, "compiler/cli", P.MAIN)
        self.assertEqual(len(P.plan(self.forks, "compiler/cli", "refs/heads/another")), 1)

    def test_a_commit_that_is_nowhere_is_refused(self):
        with self.assertRaisesRegex(ValueError, "has no commit"):
            P.plan(ONE, "compiler/cli", P.MAIN)


class Target(unittest.TestCase):
    def test_the_crate_is_told_from_its_tests_and_twins(self):
        library = "_library rule //compiler/cli:cli\n_library rule //compiler/cli:cli.tests\n" \
                  "genrule rule //compiler/cli:source_hash\n_theorem_test rule //compiler/cli:cli_test\nsource file //compiler/cli:BUILD.bazel\n"
        self.assertEqual(P.target("compiler/cli", library), ("_library", "//compiler/cli:cli"))
        hosted = "_hosted_binary rule //a:rattle\n_library rule //a:rattle.crate\n_binary rule //a:rattle.baseline\n"
        self.assertEqual(P.target("a", hosted), ("_library", "//a:rattle.crate"))
        program = "_library rule //a:verified.tests\n_binary rule //a:verified\n_verdict_test rule //a:verified_verdict_test\n"
        self.assertEqual(P.target("a", program), ("_binary", "//a:verified"))

    def test_none_or_several_is_no_guess(self):
        for kinds in ("", "genrule rule //a:b\n", "_library rule //a:b\n_binary rule //a:c\n"):
            with self.assertRaisesRegex(ValueError, "this needs one"):
                P.target("a", kinds)


BAZEL = """#!/bin/bash
case "$1 $2" in
  "query attr(proved, 0, //open:it)"*) echo //open:it ;;
  "query attr"*) ;;
  query*) crate=${3#//}; crate=${crate%:*}; [ "$crate" != unread ] || { echo "no such package" >&2; exit 7; }
          kind=_library; [[ $crate != program* ]] || kind=_binary
          echo "$kind rule //$crate:it" ;;
  "build //program:it"*) exit 0 ;;
  "build //programwrong:it"*) echo "ERROR: /w/rattle/programwrong/BUILD.bazel:6:14: Checking the verdict of //programwrong:it failed: (Exit 1): rattle"; exit 1 ;;
  test*) grep -o '//[a-z]*:it' prove-crates/BUILD.bazel
         case "$(cat prove-crates/BUILD.bazel)" in
           *//good:it*) exit 0 ;;
           *//program*) echo "ERROR: /w/rattle/prove-crates/BUILD.bazel:3:13: '//program:it' does not have mandatory providers: 'ProofInfo'"; exit 1 ;;
           *//above:it*) echo "ERROR: /w/rattle/library/std/BUILD.bazel:6:15: Checking the theorem of //library/std:std failed: (Exit 1): rattle"; exit 1 ;;
           *//wrong:it*) echo "ERROR: /w/rattle/wrong/BUILD.bazel:6:15: Checking the theorem of //wrong:it failed: (Exit 1): rattle"
                         echo "the proof is wrong"; exit 1 ;;
           *//big:it*) echo "Killed: Exit 137"; exit 1 ;;
           *//slow:it*) exec sleep 60 ;;
           *) exit 37 ;;
         esac ;;
esac
"""


class Prove(unittest.TestCase):
    def prove(self, crates, seconds=30):
        with tempfile.TemporaryDirectory() as folder:
            bazel = Path(folder, "bazel")
            bazel.write_text(BAZEL)
            with contextlib.redirect_stdout(io.StringIO()):
                return P.prove(crates.split(), Path(folder), ["bash", str(bazel)], time.monotonic() + seconds)

    def test_only_a_proof_that_ran_and_held_has_passed(self):
        results = self.prove("wrong good big broken unread")
        self.assertEqual({crate: it["state"] for crate, it in results.items()},
                         {"wrong": P.FAILED, "good": P.PASSED, "big": P.NOT_RUN, "broken": P.NOT_RUN, "unread": P.NOT_RUN})
        self.assertIn("the proof is wrong", results["wrong"]["log"])
        self.assertIn("out of memory", results["big"]["why"])
        self.assertIn("status 37", results["broken"]["why"])
        self.assertIn("no such package", results["unread"]["why"])

    def test_a_library_is_proved_by_its_theorem(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertEqual(P.check(folder, "_library", "//a:b"), ["test", "//prove-crates:theorem"])
            self.assertIn('theorem_test(name = "theorem", size = "small", crate = "//a:b")', Path(folder, "prove-crates/BUILD.bazel").read_text())

    def test_a_program_is_proved_by_its_verdict(self):
        """A theorem_test doesn't take a program, and Bazel stops before it proves anything."""
        results = self.prove("program programwrong")
        self.assertEqual({crate: it["state"] for crate, it in results.items()}, {"program": P.PASSED, "programwrong": P.FAILED})

    def test_a_proof_that_was_not_tried_is_not_called_failed(self):
        """Bazel ends with the same status when it can't read the target, or when a crate below fails."""
        self.assertEqual(self.prove("above")["above"]["state"], P.NOT_RUN)
        self.assertRegex(self.prove("above")["above"]["why"], "^it was not tried: library/std/BUILD.bazel:6:15: Checking the theorem of //library/std:std failed")
        unread = "ERROR: /w/rattle/prove-crates/BUILD.bazel:3:13: '//a:b' does not have mandatory providers: 'ProofInfo'\nERROR: Build did NOT complete successfully\n"
        self.assertEqual(P.outcome("a", 1, unread),
                         (P.NOT_RUN, "it was not tried: prove-crates/BUILD.bazel:3:13: '//a:b' does not have mandatory providers: 'ProofInfo'"))

    def test_the_peak_counts_memory_and_swap(self):
        with tempfile.TemporaryDirectory() as folder:
            page = Path(folder, "meminfo")
            page.write_text("MemTotal: 16384000 kB\nMemAvailable: 1024000 kB\nSwapTotal: 4096000 kB\nSwapFree: 3072000 kB\nHugePages_Total: 0\n")
            with unittest.mock.patch.object(P, "MEMORY", page):
                self.assertEqual(self.prove("good")["good"]["megabytes"], 16000)
            with unittest.mock.patch.object(P, "MEMORY", Path(folder, "none")):
                self.assertEqual(self.prove("good")["good"]["megabytes"], 0)

    def test_a_crate_without_proofs_is_not_called_failed(self):
        results = self.prove("open good")
        self.assertEqual([(it["state"], it["why"]) for it in results.values()],
                         [(P.NOT_RUN, "it has no proofs (proved = False)"), (P.PASSED, "")])

    def test_the_time_is_shared_and_what_it_does_not_reach_has_not_run(self):
        results = self.prove("good slow good2", seconds=2)
        self.assertEqual([(it["state"], it["why"]) for it in results.values()],
                         [(P.PASSED, ""), (P.NOT_RUN, "its time ran out"), (P.NOT_RUN, "no time was left")])


class Report(unittest.TestCase):
    def main(self, crates, *files):
        with tempfile.TemporaryDirectory() as folder:
            for number, file in enumerate(files):
                Path(folder, f"proved-{number}").mkdir()
                Path(folder, f"proved-{number}/proved.json").write_text(json.dumps(file))
            page, said = Path(folder, "summary"), io.StringIO()
            with unittest.mock.patch.dict(os.environ, {"COMMIT": ONE, "CRATES": crates, "GITHUB_STEP_SUMMARY": str(page)}), \
                    contextlib.redirect_stdout(said):
                status = P.main(["report", folder])
            return status, page.read_text()

    def test_all_passed(self):
        status, page = self.main("a b, c", {"commit": ONE, "crates": passed("a", "b")}, {"commit": ONE, "crates": passed("c")})
        self.assertEqual(status, 0)
        self.assertIn(f"## Proofs at {ONE}\n", page)
        self.assertIn("| `c` | passed | 1 min 1 s | 5120 MB |", page)

    def test_a_machine_that_died_is_listed_and_red(self):
        status, page = self.main("a, b", {"commit": ONE, "crates": passed("a")})
        self.assertEqual(status, 1)
        self.assertIn("| `b` | NOT RUN: no machine gave a result |", page)
        self.assertEqual(self.main("a")[0], 1)

    def test_a_result_of_another_commit_is_none(self):
        status, page = self.main("a", {"commit": TWO, "crates": passed("a")})
        self.assertEqual(status, 1)
        self.assertIn(f"NOT RUN: its result is of commit {TWO}", page)

    def test_a_failure_shows_its_log(self):
        failed = {"a": {"state": P.FAILED, "why": "", "seconds": 5, "log": "line 7 is wrong\n"}}
        status, page = self.main("a b", {"commit": ONE, "crates": failed | passed("b")})
        self.assertEqual(status, 1)
        self.assertIn("| `a` | failed |", page)
        self.assertIn("line 7 is wrong", page)


class Workflow(unittest.TestCase):
    def test_it_starts_by_hand_or_from_a_workflow_here_and_can_only_read(self):
        text = (WORKFLOWS / "prove-crates.yml").read_text() + (WORKFLOWS / "last-compiler.yml").read_text()
        self.assertEqual(set(re.findall(r"(?m)^  (\w+):$", re.search(r"(?ms)^on:\n(.*?)^\S", text)[1])),
                         {"workflow_dispatch", "workflow_call"})
        self.assertEqual(set(re.findall(r"(?m)^ +([a-z-]+: (?:read|write))$", text)), {"actions: read", "contents: read"})
        self.assertNotIn("secrets", text)

    def test_text_of_the_input_is_never_part_of_a_script(self):
        for name in ("prove-crates.yml", "last-compiler.yml"):
            for script in re.findall(r"(?m)^( +)(?:- )?run: (.*\n(?:\1  .*\n|\n)*)", (WORKFLOWS / name).read_text()):
                self.assertNotIn("${{", script[1], name)

    def test_the_machines_prove_with_the_compiler_of_the_commit(self):
        """Without it the job fails. A cached one of other sources would prove something else."""
        text = (WORKFLOWS / "prove-crates.yml").read_text()
        self.assertRegex(text, r"needs: \[plan, compiler\]\n")
        self.assertRegex(text, r"uses: \./\.github/workflows/last-compiler\.yml\n(?:    .*\n)*?      commit: \$\{\{ inputs\.commit \}\}\n      name: trial\n")
        self.assertNotIn("path: rattle/build/rattle\n", text)


if __name__ == "__main__":
    unittest.main()
