"""Tests for tools/check.py: it runs what the required CI jobs run."""
import importlib.util
import re
import shlex
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import pr_box
from test_ci_queue import jobs, workflow_texts

ROOT = Path(__file__).resolve().parents[2]
_spec = importlib.util.spec_from_file_location("check", ROOT / "tools/check.py")
C = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(C)

def words(steps):
    return "\n".join(" ".join(str(w) for w in s.cmd) for s in steps)


def scripts(text):
    return set(re.findall(r"scripts/(\w+\.py)", text))


def plain(cmd):
    """A command without the words that only say how it is started."""
    cmd = ["python3" if w == C.sys.executable else str(w) for w in cmd if w not in ("-B", "bash")]
    if "--shard" in cmd:  # the parts of the job together run all of them
        del cmd[cmd.index("--shard"):cmd.index("--shard") + 2]
    return cmd


class Ci:
    """What antt.yml runs on a pull request that changes `files`, read from the workflow itself."""

    def __init__(self, files):
        self.jobs = jobs(workflow_texts()["antt.yml"])
        self.required = re.search(r"^    needs: \[(.+)\]$", self.jobs["ci-ok"], re.M)[1].split(", ")
        self.outputs = C.stack_scope(files, "BASE")
        for name, pattern in re.findall(r"echo \"(\w+)=\$\(touches '(.+)'\)\"", self.jobs["changes"]):
            self.outputs[name] = "true" if any(re.search(pattern, f) for f in files) else "false"

    def holds(self, condition):
        """Whether an `if:` of a job or a step lets it run; a condition that is not known here is an error."""
        condition = re.sub(r"\s*&& \(github\.event_name != 'pull_request' \|\| needs\.repo\.result == 'success'\)", "", condition)
        for part in condition.strip("${} ").split(" && "):
            asked = re.fullmatch(r"needs\.changes\.outputs\.(\w+) (==|!=) '(\w*)'", part)
            if asked:
                if (self.outputs[asked[1]] == asked[3]) != (asked[2] == "=="):
                    return False
            elif part not in ("!cancelled()", "strategy.job-index == 0"):
                raise AssertionError(f"antt.yml has a condition that this test cannot judge: {part}")
        return True

    def commands(self, job):
        """[(folder, words)] of every line that the job's steps run."""
        head, steps = self.jobs[job].split("    steps:\n", 1)
        if not self.holds(re.search(r"^    if: (.+)$", head, re.M)[1]):
            return []
        folder = re.search(r"^        working-directory: (.+)$", head, re.M)
        found = []
        for step in re.split(r"^      - ", steps, flags=re.M)[1:]:
            step = "        " + step
            condition = re.search(r"^        if: (.+)$", step, re.M)
            run = re.search(r"^        run: (?:\|\n((?: {10}.*\n|\n)+)|(.+))", step, re.M)
            if not run or (condition and not self.holds(condition[1])):
                continue
            env = dict(re.findall(r"^          (\w+): \$\{\{ needs\.changes\.outputs\.(\w+) \}\}$", step, re.M))
            at = re.search(r"^        working-directory: (.+)$", step, re.M) or folder
            for line in (run[1] or run[2]).splitlines():
                words = [w for word in shlex.split(line, comments=True)
                         for w in (self.outputs[env[word[1:]]].split() if word[1:] in env else [word])]
                found.append((at[1] if at else ".", plain(words)))
        return found


class SameAsCi(unittest.TestCase):
    CHANGES = ([".github/workflows/antt.yml"], [".github/scripts/stack_browser.py"], [".github/scripts/stack_scope.py"],
               ["antt/lib/x.antt"], ["antt/crates/antt-text/src/lib.rs"], ["stack/ui-web/src/lib.rs"],
               ["stack/postgres/src/lib.rs"], ["stack/cargo-rattle/cargo-rattle"], ["stack/README.md"], ["stack/test.sh"],
               ["docs/a.md"])

    def setUp(self):
        self.jobs = jobs(workflow_texts()["antt.yml"])

    def test_every_repo_check_of_ci_runs_here(self):
        here = C.steps_for([".github/workflows/antt.yml"], "BASE", "UP")
        self.assertLessEqual(scripts(self.jobs["repo"]) - {"tree_checks.py"}, scripts(words(here)))
        for check in C.tree_checks.CHECKS:  # one only warns, on a pull request and on main
            self.assertEqual(check.name in [s.name for s in here], not check.warns, check.name)
        self.assertIn("unittest discover -s .github/scripts", words(here))

    def test_ci_runs_what_check_runs(self):
        # What --before-ci leaves out runs in the job it names, for the same change and with the same words;
        # what no required job runs is not left out. Both are read from the two lists themselves.
        jobs_named = set()
        for files in self.CHANGES:
            ci, repo = Ci(files), len(C.steps_for(files, "BASE", "UP", quick=True))
            here, left = C.before_ci(C.steps_for(files, "BASE", "UP"))
            for step in left:
                self.assertIn((step.cwd, plain(step.cmd)), ci.commands(step.job), f"{files}: {step.name}")
                self.assertIn(step.job, ci.required)
                self.assertNotIn("continue-on-error", ci.jobs[step.job])
                jobs_named.add(step.job)
            for step in here[repo:]:
                for job in ("antt", "stack"):
                    self.assertNotIn((step.cwd, plain(step.cmd)), ci.commands(job), f"{files}: {step.name}")
        self.assertEqual(jobs_named, {"antt", "stack"})

    def test_every_folder_of_python_tests_in_stack_has_a_step(self):
        folders = {p.parent.relative_to(ROOT).as_posix() for p in (ROOT / "stack").glob("*/tests/test_*.py")}
        self.assertTrue(folders)
        for folder in folders:
            self.assertIn((".", ["python3", "-m", "unittest", "discover", "-s", folder]), Ci(["stack/test.sh"]).commands("stack"))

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

    def run_main(self, codes, *argv, files="docs/a.md", conflict=0, heads=("0123456789ab",), statuses=("",)):
        said, self.ran = [], []
        answers = {"merge-base": "b" * 40, "merge-tree": "t" * 40, "diff": files + "\n", "rev-list": "0"}
        heads, statuses = list(heads), list(statuses)

        def take(values):
            return values.pop(0) if len(values) > 1 else values[0]

        def git(*a, check=True):
            out = take(heads) if a[0] == "rev-parse" else take(statuses) if a[0] == "status" else answers[a[0]]
            return mock.Mock(stdout=out, returncode=conflict if a[0] == "merge-tree" else 0)

        def run(step):
            self.ran.append(step.name)
            return codes, "", 0
        with mock.patch.object(C, "git", git), mock.patch.object(C, "fetch", lambda url, ref: ref), \
                mock.patch.object(C, "run", run), \
                mock.patch("builtins.print", lambda *a, **k: said.append(" ".join(map(str, a)))):
            return C.main(list(argv)), "\n".join(said)

    def test_a_pass_prints_the_line_the_gate_accepts(self):
        code, said = self.run_main(0)
        self.assertEqual(code, 0)
        self.assertEqual(pr_box.named(said), ["0123456789ab"])

    def test_before_ci_runs_no_stack_step(self):
        code, said = self.run_main(0, "--before-ci", files="stack/ui-web/src/lib.rs")
        self.assertEqual((code, pr_box.named(said)), (0, ["0123456789ab"]))
        self.assertIn("`tools/check.py --before-ci` passed at", said)
        self.assertEqual(self.ran, [s.name for s in C.repo_steps("BASE", "UP") if not s.missing])
        self.assertRegex(said, "left to the pull request's CI: stack crate tests, .*cargo rattle, browser tests")

    def test_before_ci_runs_what_no_job_of_ci_runs(self):
        with mock.patch.object(C.shutil, "which", lambda name: name), mock.patch.object(C.tree_checks, "missing", lambda *_: None):
            self.run_main(0, "--before-ci", files="antt/lib/x.antt\n.github/scripts/plan.py")
        self.assertIn("format of antt", self.ran)
        self.assertIn("planted CI bugs are caught", self.ran)
        self.assertNotIn("release build", self.ran)

    def test_a_branch_that_conflicts_with_main_gets_no_line(self):
        for argv in ([], ["--before-ci"]):
            code, said = self.run_main(0, *argv, conflict=1)
            self.assertEqual((code, self.ran, pr_box.named(said)), (1, [], []), argv)

    def test_no_line_after_a_failure_or_a_quick_run(self):
        code, said = self.run_main(1)
        self.assertEqual((code, pr_box.named(said)), (1, []))
        self.assertEqual(pr_box.named(self.run_main(1, "--before-ci")[1]), [])
        self.assertEqual(pr_box.named(self.run_main(0, "--quick")[1]), [])

    def test_a_commit_made_during_the_checks_gets_no_green_line(self):
        # The first rev-parse is before the steps, the second after: a commit landed meanwhile.
        for argv in ([], ["--before-ci"]):
            code, said = self.run_main(0, *argv, heads=("0123456789ab", "fedcba987654"))
            self.assertEqual(code, 1, argv)
            self.assertEqual(pr_box.named(said), [], argv)
            self.assertIn("HEAD moved from 0123456789ab to fedcba987654", said)
            self.assertIn("there is no receipt for it", said)
            code, said = self.run_main(0, *argv)
            self.assertEqual((code, pr_box.named(said)), (0, ["0123456789ab"]), argv)

    def test_a_tree_changed_during_the_checks_gets_no_green_line(self):
        for argv in ([], ["--before-ci"]):
            code, said = self.run_main(0, *argv, statuses=("", " M docs/a.md"))
            self.assertEqual(code, 1, argv)
            self.assertEqual(pr_box.named(said), [], argv)
            self.assertIn("the working tree changed", said)
            self.assertIn("there is no receipt for it", said)
            code, said = self.run_main(0, *argv)
            self.assertEqual((code, pr_box.named(said)), (0, ["0123456789ab"]), argv)

    def test_a_merge_with_main_gets_no_line_if_head_moved_during_the_checks(self):
        branch, ours = "a" * 40, "d" * 40
        with mock.patch.object(C, "merge_of", lambda commit, main_ref: ours if commit == branch else None):
            code, said = self.run_main(0, "--merge-of", branch, heads=("0123456789ab", "fedcba987654"))
        self.assertEqual((code, pr_box.named(said)), (1, []))
        self.assertIn("HEAD moved from 0123456789ab to fedcba987654", said)

    def test_a_merge_with_main_names_the_branch_and_not_the_merge(self):
        branch, ours = "a" * 40, "d" * 40
        for codes, argv, wanted in ((0, [], [branch[:12]]), (0, ["--before-ci"], [branch[:12]]), (1, [], []), (0, ["--quick"], [])):
            with mock.patch.object(C, "merge_of", lambda commit, main_ref: ours if commit == branch else None):
                code, said = self.run_main(codes, *argv, "--merge-of", branch)
            self.assertEqual((code, pr_box.named(said)), (codes, wanted), argv)
            self.assertIn(f" at {branch[:12]}, merged with main at {ours[:12]}", said)
            self.assertNotIn("0123456789ab", said)

    def test_a_commit_that_was_not_merged_with_main_gets_no_line(self):
        for commit in ("a" * 40, ""):
            with mock.patch.object(C, "merge_of", lambda *_: None):
                code, said = self.run_main(0, "--merge-of", commit)
            self.assertEqual((code, self.ran, pr_box.named(said)), (2, [], []))
            self.assertIn("is not the clean merge of", said)


class MergeOf(unittest.TestCase):
    """--merge-of believes nothing it is told: it reads the merge itself."""

    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        at = mock.patch.object(C, "ROOT", Path(made.name))
        at.start()
        self.addCleanup(at.stop)
        self.git("init", "--quiet", "--initial-branch=main")
        first = self.commit("first")
        self.topic = self.commit("topic", first)
        self.other = self.commit("other", first)
        self.main = self.commit("main", first)

    def git(self, *args):
        who = ["-c", "user.name=test", "-c", "user.email=test@localhost"]
        return subprocess.run(["git", *who, *args], cwd=C.ROOT, check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, name, on=None):
        if on:
            self.git("switch", "--quiet", "--detach", on)
        (C.ROOT / name).write_text(name)
        self.git("add", name)
        self.git("commit", "--quiet", "-m", name)
        return self.git("rev-parse", "HEAD")

    def merge(self, one, two):
        self.git("switch", "--quiet", "--detach", one)
        self.git("merge", "--quiet", "--no-ff", "-m", "merge", two)

    def test_a_clean_merge_names_the_commit_of_main(self):
        for pair in ((self.main, self.topic), (self.topic, self.main)):
            self.merge(*pair)
            self.assertEqual(C.merge_of(self.topic, self.main), self.main)
        # main may have moved on while the run was set up.
        later = self.git("commit-tree", "-p", self.main, "-m", "later", f"{self.main}^{{tree}}")
        self.assertEqual(C.merge_of(self.topic, later), self.main)

    def test_a_commit_that_is_no_parent_is_refused(self):
        self.merge(self.main, self.topic)
        for commit in (self.other, self.topic[:12], "", "HEAD^2"):
            self.assertIsNone(C.merge_of(commit, self.main), commit)
        self.git("switch", "--quiet", "--detach", self.topic)
        self.assertIsNone(C.merge_of(self.topic, self.main))

    def test_a_merge_with_something_else_than_main_is_refused(self):
        self.merge(self.other, self.topic)
        self.assertIsNone(C.merge_of(self.topic, self.main))
        # Landed on main through a merge of its own: in main's history, but never main itself.
        self.git("switch", "--quiet", "--detach", self.main)
        self.git("merge", "--quiet", "--no-ff", "-m", "land", self.other)
        landed = self.git("rev-parse", "HEAD")
        self.merge(self.other, self.topic)
        self.assertIsNone(C.merge_of(self.topic, landed))

    def test_a_merge_that_changes_something_by_itself_is_refused(self):
        self.merge(self.main, self.topic)
        (C.ROOT / "slipped-in").write_text("x")
        self.git("add", "slipped-in")
        self.git("commit", "--quiet", "--amend", "-m", "merge")
        self.assertIsNone(C.merge_of(self.topic, self.main))


if __name__ == "__main__":
    unittest.main()
