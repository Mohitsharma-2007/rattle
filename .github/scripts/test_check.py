"""Tests for tools/check.py: it runs what the required CI jobs run."""
import importlib.util
import re
import unittest
from pathlib import Path
from unittest import mock

import pr_box
from test_ci_queue import jobs, workflow_texts

ROOT = Path(__file__).resolve().parents[2]
_spec = importlib.util.spec_from_file_location("check", ROOT / "tools/check.py")
C = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(C)

# On a pull request this one only warns.
WARNS = {"redtest_checklist.py"}


def words(steps):
    return "\n".join(" ".join(str(w) for w in s.cmd) for s in steps)


def scripts(text):
    return set(re.findall(r"scripts/(\w+\.py)", text))


class SameAsCi(unittest.TestCase):
    def setUp(self):
        self.jobs = jobs(workflow_texts()["antt.yml"])

    def test_every_repo_check_of_ci_runs_here(self):
        here = C.steps_for([".github/workflows/antt.yml"], "BASE", "UP")
        self.assertLessEqual(scripts(self.jobs["repo"]) - WARNS, scripts(words(here)))
        self.assertIn("actionlint", words(here))
        self.assertIn("unittest discover -s .github/scripts", words(here))

    def test_every_command_of_the_build_job_runs_here(self):
        here = words(C.antt_steps([]))
        for cmd in ("cargo build --release -p antt -p antt-core", "antt_std_check.py", "first_proof.py"):
            self.assertIn(cmd, self.jobs["antt"])
            self.assertIn(cmd, here)

    def test_every_stack_test_of_ci_runs_here(self):
        here = words(C.stack_steps(["stack/test.sh"], "BASE"))
        for path in re.findall(r"stack/[\w./-]+", self.jobs["stack"].split("steps:")[1]):
            if not path.endswith("/"):
                self.assertIn(path, here)

    def test_the_browser_tests_of_ci_run_here(self):
        self.assertIn("stack_browser.py $TESTS", self.jobs["stack"])
        for files, wanted in ((["stack/test.sh"], ["app/test.py", "ui-web/test.py", "ui-web/test_lazy.py"]),
                              (["stack/ui-pwa/src/lib.rs"], ["ui-pwa/test.py"]), (["stack/postgres/src/lib.rs"], [])):
            steps = [s.cmd for s in C.stack_steps(files, "BASE") if s.name == "browser tests"]
            self.assertEqual(len(steps), 1 if wanted else 0, files)
            for test in wanted:
                self.assertIn(test, steps[0])
        # A changed runner is tried out before a pull request asks CI to use it.
        for own in ("stack_scope.py", "stack_browser.py"):
            names = [s.name for s in C.steps_for([".github/scripts/" + own], "BASE", "UP")]
            self.assertIn("browser tests", names)


class Scope(unittest.TestCase):
    def names(self, *files, **kw):
        return [s.name for s in C.steps_for(list(files), "BASE", "UP", **kw)]

    def test_a_docs_change_runs_only_the_repo_checks(self):
        self.assertEqual(self.names("docs/a.md"), [s.name for s in C.repo_steps("BASE", "UP")])

    def test_antt_and_stack_changes_add_their_own(self):
        self.assertIn("release build", self.names("antt/lib/x.antt"))
        self.assertIn("cargo test -p antt-text", self.names("antt/crates/antt-text/src/lib.rs"))
        self.assertNotIn("release build", self.names("stack/ui/src/lib.rs"))
        self.assertIn("stack crate tests", self.names("stack/ui/src/lib.rs"))

    def test_quick_leaves_the_builds_out(self):
        self.assertNotIn("release build", self.names("antt/lib/x.antt", quick=True))

    def test_the_long_test_programs_are_named_and_not_run(self):
        step = [s for s in C.antt_steps(["antt/crates/antt-elab/src/lib.rs"]) if "antt-elab" in s.name][0]
        self.assertIn("devloop.sh antt-elab", step.missing)


class Report(unittest.TestCase):
    def test_a_failure_does_not_hide_the_next_one(self):
        steps = [C.Step("a", ["a"]), C.Step("b", ["b"]), C.Step("c", ["c"], missing="no c"), C.Step("d", ["d"])]
        codes = {"a": 1, "b": 0, "d": 1}
        said = []
        got = C.report(steps, lambda s: (codes[s.name], "out", 0), said.append)
        self.assertEqual(got, (["a", "d"], ["c"]))
        self.assertTrue(any("NOT RUN  c" in line for line in said))

    def test_a_failure_is_named_however_much_is_printed_after_it(self):
        rest = [f"line {n}" for n in range(500)]
        for name in ("FAIL: test_x (test_y.Z.test_x)", "ERROR: test_x (test_y.Z.test_x)", "test tests::a ... FAILED",
                     "error[E0308]: mismatched types", "error: could not compile", "FAIL log/src/lib.rs: 'a' -> 'b'",
                     "MISSED  test_check.test_x (tools/check.py): no test failed"):
            said = []
            C.report([C.Step("a", ["a"])], lambda s: (1, "\n".join(["before", name, *rest]), 0), said.append)
            lines = [line.strip() for line in "\n".join(said).splitlines()]
            self.assertIn(name, lines)
            self.assertEqual(lines[2:-1], ["(the last 40 of 502 lines)", *rest[-40:]])

    def test_why_a_planted_bug_failed_is_shown_too(self):
        why = ["FAIL a/src/lib.rs: x -> y", "     errored: wanted only one to fail, got ['one', 'two']", "two said:",
               "thread 'tests::two' (7) panicked at a/src/tests.rs:47:66:", "FAIL a/src/lib.rs: v -> w",
               "     undetected: every test passed"]
        rest = [f"ok   {n}" for n in range(500)]
        self.assertEqual(C.shown("\n".join(why + rest)), [*why, "(the last 40 of 506 lines)", *rest[-40:]])

    def test_a_short_output_is_shown_whole_and_a_long_list_of_failures_is_cut(self):
        self.assertEqual(C.shown("FAIL: a\nb\n"), ["FAIL: a", "b"])
        self.assertEqual(C.shown("\n".join(map(str, range(40)))), [str(n) for n in range(40)])
        many = C.shown("\n".join([f"FAIL: {n}" for n in range(90)] + ["end"] * 40))
        self.assertEqual(many[:32], [*(f"FAIL: {n}" for n in range(30)), "(60 more lines like these)", "(the last 40 of 130 lines)"])
        self.assertEqual(many[32:], ["end"] * 40)

    def run_main(self, codes, *argv, heads=("0123456789ab",), statuses=("",)):
        said = []
        answers = {"merge-base": "b" * 40, "merge-tree": "t" * 40, "diff": "docs/a.md\n", "rev-list": "0"}
        heads, statuses = list(heads), list(statuses)

        def take(values):
            return values.pop(0) if len(values) > 1 else values[0]

        def git(*a, check=True):
            out = take(heads) if a[0] == "rev-parse" else take(statuses) if a[0] == "status" else answers[a[0]]
            return mock.Mock(stdout=out, returncode=0)
        with mock.patch.object(C, "git", git), mock.patch.object(C, "fetch", lambda url, ref: ref), \
                mock.patch.object(C, "run", lambda s: (codes, "", 0)), \
                mock.patch("builtins.print", lambda *a, **k: said.append(" ".join(map(str, a)))):
            return C.main(list(argv)), "\n".join(said)

    def test_a_pass_prints_the_line_the_gate_accepts(self):
        code, said = self.run_main(0)
        self.assertEqual(code, 0)
        self.assertEqual(pr_box.named(said), ["0123456789ab"])

    def test_no_line_after_a_failure_or_a_quick_run(self):
        code, said = self.run_main(1)
        self.assertEqual((code, pr_box.named(said)), (1, []))
        self.assertEqual(pr_box.named(self.run_main(0, "--quick")[1]), [])

    def test_a_commit_made_during_the_checks_gets_no_green_line(self):
        # The first rev-parse is before the steps, the second after: a commit landed meanwhile.
        code, said = self.run_main(0, heads=("0123456789ab", "fedcba987654"))
        self.assertEqual(code, 1)
        self.assertEqual(pr_box.named(said), [])
        self.assertIn("HEAD moved from 0123456789ab to fedcba987654", said)

    def test_a_tree_changed_during_the_checks_gets_no_green_line(self):
        code, said = self.run_main(0, statuses=("", " M docs/a.md"))
        self.assertEqual(code, 1)
        self.assertEqual(pr_box.named(said), [])
        self.assertIn("the working tree changed", said)


if __name__ == "__main__":
    unittest.main()
