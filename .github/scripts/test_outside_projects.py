# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""outside_projects.py says what a new compiler did to projects of others, and outside-projects.yml gives them no rights."""
import contextlib
import copy
import io
import json
import re
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import outside_projects as op

WORKFLOW = (op.LIST.parent / "workflows/outside-projects.yml").read_text(encoding="utf-8")
OLD, NEW, THEIRS = "a" * 40, "b" * 40, "c" * 40
PROJECT = {"name": "one", "repository": "https://github.com/some/one", "commit": THEIRS, "rattle": "../rattle/rattle",
           "minutes": 10, "steps": [["build", "//:lib"], ["test", "//:tests"]]}


def listed(**changes):
    return {"projects": [{**copy.deepcopy(PROJECT), **changes}], "looked_at": []}


def result(side, passed, end, **changes):
    return {"name": "one", "side": side, "commit": THEIRS, "compiler": NEW if side == "new" else OLD,
            "passed": passed, "end": end, "why": "", **changes}


def bootstrap(number, commit, day, **changes):
    return {"id": number, "head_sha": commit, "head_branch": "main", "event": "push", "conclusion": "success",
            "path": ".github/workflows/bootstrap.yml", "created_at": f"2026-12-{day:02}T01:23:00Z", **changes}


class Machine(op.Runner):
    """Writes down each command. The statuses are of the commands that may run a project's code, in order."""

    def __init__(self, bazel=(), git=0, minutes=0):
        self.said, self.bazel, self.git, self.minutes, self.now = [], list(bazel), git, minutes, 0

    def own(self, *words):
        self.said.append(("own", words))

    def theirs(self, words, folder, seconds):
        self.said.append(("theirs", tuple(words), str(folder), seconds))
        if words[0] == "bazel":
            self.now += self.minutes * 60
            return self.bazel.pop(0)
        return self.git if words[0] == "git" else 0

    def clock(self):
        return self.now


class TheList(unittest.TestCase):
    def refused(self, says, **changes):
        self.assertIn(says, "\n".join(op.problems(listed(**changes))))

    def test_the_list_of_this_repository_is_well_formed(self):
        self.assertEqual(op.problems(json.loads(op.LIST.read_text(encoding="utf-8"))), [])
        self.assertEqual(op.problems(listed()), [])

    def test_a_branch_a_tag_or_a_short_id_is_no_pinned_commit(self):
        for commit in ("main", "v1.0", "c" * 12, "C" * 40, THEIRS + "\n"):
            self.refused("full id", commit=commit)

    def test_only_a_public_address_is_a_repository(self):
        for address in ("git@github.com:some/one", "http://github.com/some/one", "https://x:y@github.com/some/one", "--upload-pack=x"):
            self.refused("https address", repository=address)

    def test_the_module_stays_beside_the_project(self):
        for folder in ("/etc", "../../x", ".", "../.."):
            self.refused("beside it", rattle=folder)
        self.assertEqual(op.module_folder(PROJECT), "rattle/rattle")
        self.assertEqual(op.module_folder({**PROJECT, "rattle": "third_party/rattle"}), "one/third_party/rattle")

    def test_a_step_is_a_plain_build_or_test(self):
        for step in (["run", "//:x"], ["build"], ["build", "--config"], ["build", "//:x; true"], ["test", "$(id)", "//:x"], []):
            self.refused("a step is", steps=[step])
        self.refused("no steps", steps=[])

    def test_a_project_cannot_ask_for_more_time_than_its_job_has(self):
        self.refused("minutes", minutes=op.MOST_MINUTES + 1)
        limit = re.search(r"  project:\n(?:    .*\n)*?    timeout-minutes: (\d+)", WORKFLOW)
        self.assertGreaterEqual(int(limit.group(1)), op.MOST_MINUTES + 30)

    def test_who_looked_says_at_what_and_why(self):
        for line, says in (({"because": " "}, "because"), ({"name": "two"}, "not a project"), ({"new": "main"}, "full id"), ({"commit": "main"}, "full id")):
            line = {"name": "one", "commit": PROJECT["commit"], "new": NEW, "because": "x", **line}
            self.assertIn(says, "\n".join(op.problems({**listed(), "looked_at": [line]})))
        self.assertIn("commit", "\n".join(op.problems({**listed(), "looked_at": [{"name": "one", "new": NEW, "because": "x"}]})))


class TheCompilers(unittest.TestCase):
    SOURCE, LAST = {"from source": "of-source"}, {"by last-compiler.yml": "of-last"}

    def pick(self, runs, *numbers, held=None):
        """held: what a run has, by its number; the others have a compiler from source."""
        return op.pick(runs, lambda run: (held or {}).get(run["id"], self.SOURCE), *numbers)

    def test_without_numbers_the_two_newest_good_runs_on_main(self):
        runs = [bootstrap(1, OLD, 1), bootstrap(3, NEW, 20), bootstrap(2, NEW, 14), bootstrap(4, "d" * 40, 21, conclusion="failure"),
                bootstrap(5, "e" * 40, 22, head_branch="mine"), bootstrap(6, "f" * 40, 23, path=".github/workflows/other.yml")]
        self.assertEqual(self.pick(runs), {"last": {"run": 1, "commit": OLD, "made": "from source", "artifact": "of-source"},
                                           "new": {"run": 3, "commit": NEW, "made": "from source", "artifact": "of-source"}})

    def test_a_run_that_holds_no_compiler_is_passed_over(self):
        runs = [bootstrap(number, str(number) * 40, number) for number in (1, 2, 3, 4)]
        picked = self.pick(runs, held={4: {}, 2: {}})
        self.assertEqual((picked["last"]["run"], picked["new"]["run"]), (1, 3))
        for held in ({4: {}, 3: {}, 2: {}, 1: {}}, {4: {}, 3: {}, 2: {}}):
            with self.assertRaisesRegex(ValueError, "holds"):
                self.pick(runs, held=held)

    def test_a_run_that_is_named_and_holds_no_compiler_is_refused(self):
        runs = [bootstrap(1, OLD, 1), bootstrap(2, NEW, 7), bootstrap(3, "d" * 40, 14)]
        for numbers in (("2",), ("3", "2")):
            with self.assertRaisesRegex(ValueError, "run 2 holds no compiler"):
                self.pick(runs, *numbers, held={2: {}})

    def test_either_kind_is_compared_and_the_summary_says_which(self):
        runs = [bootstrap(1, OLD, 1), bootstrap(2, NEW, 7)]
        picked = self.pick(runs, held={2: self.LAST})
        self.assertEqual((picked["last"]["artifact"], picked["new"]["artifact"]), ("of-source", "of-last"))
        text = op.compilers_text(picked)
        self.assertIn(f"- last: commit {OLD}, made from source in run 1\n", text)
        self.assertIn(f"- new: commit {NEW}, made by last-compiler.yml in run 2\n", text)
        self.assertEqual(self.pick(runs, held={2: {**self.SOURCE, **self.LAST}})["new"]["made"], "from source")

    def test_the_last_one_is_older_than_the_new_one(self):
        runs = [bootstrap(1, OLD, 1), bootstrap(2, NEW, 7), bootstrap(3, "d" * 40, 14)]
        self.assertEqual(self.pick(runs, "2")["last"]["run"], 1)
        self.assertEqual(self.pick(runs, "3", "1")["last"]["run"], 1)

    def test_a_run_that_did_not_pass_on_main_is_refused(self):
        runs = [bootstrap(1, OLD, 1), bootstrap(2, NEW, 7, head_branch="mine")]
        with self.assertRaisesRegex(ValueError, "2 is not a run"):
            self.pick(runs, "2")

    def test_a_pull_request_from_a_branch_called_main_does_not_count(self):
        runs = [bootstrap(1, OLD, 1), bootstrap(2, NEW, 7, event="schedule"), bootstrap(3, "d" * 40, 14, event="pull_request")]
        self.assertEqual(self.pick(runs)["new"]["run"], 2)

    def test_one_compiler_is_not_compared_with_itself(self):
        runs = [bootstrap(1, NEW, 1), bootstrap(2, NEW, 7)]
        for numbers in ((), ("2", "1")):
            with self.assertRaises(ValueError):
                self.pick(runs, *numbers)


class OneProject(unittest.TestCase):
    def run_it(self, machine, **changes):
        with tempfile.NamedTemporaryFile() as compiler:
            return op.run(machine, {**copy.deepcopy(PROJECT), **changes}, "new", NEW, compiler.name)

    def test_the_first_step_that_fails_ends_the_run(self):
        self.assertEqual((self.run_it(Machine([0, 0]))["passed"], self.run_it(Machine([0, 0]))["end"]), (2, "passed"))
        for statuses, passed in (([1], 0), ([0, 3], 1)):
            found = self.run_it(Machine(statuses))
            self.assertEqual((found["passed"], found["end"]), (passed, "failed"))

    def test_a_step_that_was_stopped_is_out_of_time_and_not_wrong(self):
        for status in (124, 137):
            self.assertEqual(self.run_it(Machine([0, status]))["end"], "slow")

    def test_the_steps_share_the_minutes(self):
        machine = Machine([0, 0], minutes=7)
        self.run_it(machine)
        self.assertEqual([it[3] for it in machine.said if it[0] == "theirs" and it[1][0] == "bazel"], [600, 180])
        self.assertEqual(self.run_it(Machine([0, 0], minutes=10))["end"], "slow")

    def test_what_cannot_be_fetched_is_not_run(self):
        machine = Machine(git=128)
        found = self.run_it(machine)
        self.assertEqual((found["end"], found["passed"]), ("not run", 0))
        self.assertIn("could not be fetched", found["why"])
        self.assertFalse([it for it in machine.said if it[1][0] == "bazel"])

    def test_only_the_pinned_commits_are_fetched(self):
        machine = Machine([0, 0])
        self.run_it(machine)
        fetched = [it[1][-2:] for it in machine.said if "fetch" in it[1]]
        self.assertEqual(fetched, [(op.OURS, NEW), ("https://github.com/some/one", THEIRS)])

    def test_their_code_gets_another_user_and_an_empty_environment(self):
        with mock.patch.object(op.subprocess, "run") as started, mock.patch.dict(op.os.environ, {"GH_TOKEN": "nobody's"}), \
                contextlib.redirect_stdout(io.StringIO()) as said:
            started.return_value.returncode = 0
            op.Runner().theirs(["bazel", "build", "//:x"], "/srv/outside/one", 60)
        words = started.call_args.args[0]
        self.assertEqual(words[:6], ["sudo", "-n", "-u", "outside", "env", "-i"])
        self.assertEqual({it.split("=")[0] for it in words[7:words.index("timeout")]}, {"HOME", "USER", "LANG", "PATH"})
        self.assertNotIn("nobody's", " ".join(words))
        stop, back = said.getvalue().split()
        self.assertEqual(back, "::" + stop.removeprefix("::stop-commands::") + "::")


class TheResult(unittest.TestCase):
    def say(self, last, new, looked=(), pin=PROJECT["commit"]):
        data = {**listed(), "looked_at": [{"name": "one", "commit": pin, "new": commit, "because": "their proof was wrong"} for commit in looked]}
        return op.say(data, [it for it in (last, new) if it], NEW)

    def test_worse_holds_the_release(self):
        for last, new in (((2, "passed"), (1, "failed")), ((1, "failed"), (0, "failed")), ((2, "passed"), (1, "slow"))):
            text, may_go_on = self.say(result("last", *last), result("new", *new))
            self.assertIn("| one | worse |", text)
            self.assertFalse(may_go_on)

    def test_same_and_better_do_not(self):
        for last, new, word in (((2, "passed"), (2, "passed"), "same"), ((1, "failed"), (1, "failed"), "same"), ((0, "failed"), (2, "passed"), "better")):
            text, may_go_on = self.say(result("last", *last), result("new", *new))
            self.assertIn(f"| one | {word} |", text)
            self.assertTrue(may_go_on)

    def test_a_project_that_fails_with_both_says_where(self):
        text, _ = self.say(result("last", 1, "failed"), result("new", 1, "failed"))
        self.assertEqual(text.count("failed in `bazel test //:tests`"), 2)

    def test_when_nothing_ran_the_release_waits(self):
        for last, new in ((None, None), (result("last", 2, "passed"), None), (result("last", 0, "slow"), result("new", 0, "slow")),
                          (result("last", 0, "not run", why="gone"), result("new", 2, "passed"))):
            text, may_go_on = self.say(last, new)
            self.assertIn("| one | not run |", text)
            self.assertFalse(may_go_on)

    def test_a_result_of_another_commit_does_not_count(self):
        for changes in ({"commit": "d" * 40}, {"compiler": "d" * 40}):
            self.assertIn("| one | not run |", self.say(result("last", 2, "passed"), result("new", 2, "passed", **changes))[0])

    def test_somebody_who_looked_lets_this_compiler_go_on_and_no_other(self):
        worse = result("last", 2, "passed"), result("new", 1, "failed")
        text, may_go_on = self.say(*worse, looked=[NEW])
        self.assertTrue(may_go_on)
        self.assertIn("worse, looked at: their proof was wrong", text)
        self.assertFalse(self.say(*worse, looked=[OLD])[1])
        # Main's list may have another commit of the project, whose fault is another one.
        text, may_go_on = self.say(*worse, looked=[NEW], pin="d" * 40)
        self.assertFalse(may_go_on)
        self.assertIn(f"one at {PROJECT['commit']}", text)

    def test_the_result_of_the_last_attempt_counts(self):
        self.assertIn("name: result-${{ matrix.name }}-${{ matrix.side }}-${{ github.run_attempt }}\n", WORKFLOW)
        with tempfile.TemporaryDirectory() as folder:
            for side, attempt, passed, end in (("last", 1, 2, "passed"), ("new", 1, 1, "failed"), ("new", 2, 2, "passed")):
                path = Path(folder) / f"result-one-{side}-{attempt}" / f"one-{side}.json"
                path.parent.mkdir()
                path.write_text(json.dumps(result(side, passed, end)))
            (Path(folder) / "list").write_text("{}")
            with mock.patch.object(op, "load", listed), contextlib.redirect_stdout(io.StringIO()) as said:
                op.main(["say", folder, NEW, str(Path(folder) / "list")])
            self.assertIn("| one | same |", said.getvalue())

    def test_the_lines_of_another_list_count_only_when_they_say_why(self):
        good = {"name": "one", "commit": PROJECT["commit"], "new": NEW, "because": "their proof was wrong"}
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "list.json"
            path.write_text(json.dumps({"projects": "another form", "looked_at": [good, {**good, "because": " "}, {"name": "one", "new": NEW}]}))
            self.assertEqual(op.reviews(path), [good])
            path.write_text("{}")
            self.assertEqual(op.reviews(path), [])


class TheWorkflow(unittest.TestCase):
    def job(self, name):
        return re.search(rf"^  {name}:\n(?:(?:    .*)?\n)+", WORKFLOW, re.M).group(0)

    def test_the_job_that_runs_their_code_has_no_right_and_no_secret(self):
        job = self.job("project")
        self.assertIn("\n    permissions: {}\n", job)
        for word in ("secrets", "github.token", "GH_TOKEN", "id-token", "environment:", "actions/cache"):
            self.assertNotIn(word, job)
        self.assertNotIn("secrets.", WORKFLOW)
        self.assertNotIn("secrets: inherit", WORKFLOW)

    def test_the_artifact_that_was_picked_is_the_one_that_is_fetched(self):
        self.assertIn('--name "$(jq -r ".$side.artifact" picked.json)"', self.job("compilers"))

    def test_only_that_job_runs_their_code(self):
        for name in ("compilers", "result"):
            self.assertNotIn("outside_projects.py run", self.job(name))
        self.assertIn("outside_projects.py run", self.job("project"))

    def test_both_compilers_and_every_project_have_a_job(self):
        self.assertIn("side: [last, new]", self.job("project"))
        self.assertIn("fromJSON(needs.compilers.outputs.names)", self.job("project"))

    def test_a_job_that_broke_still_reaches_the_table(self):
        self.assertIn("!cancelled() && needs.compilers.result == 'success'", self.job("result"))


if __name__ == "__main__":
    unittest.main()
