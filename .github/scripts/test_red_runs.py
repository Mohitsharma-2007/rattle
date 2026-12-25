"""red_runs.py: a red run of a workflow beside ci-ok's holds the merge, whichever way it is made."""
import contextlib
import io
import unittest

import red_runs as R

HEAD = "a" * 40


def job(name, conclusion="success", status="completed", machine=True, labels=()):
    return {"name": name, "status": status, "conclusion": conclusion, "runner_name": "m" if machine else "",
            "steps": [], "labels": list(labels), "html_url": "https://example.org/" + name.replace(" ", "-")}


def run(number, conclusion="failure", event="pull_request", file="rattle-programs.yml", status="completed"):
    return {"id": number, "event": event, "path": f".github/workflows/{file}", "status": status, "conclusion": conclusion,
            "run_started_at": f"2026-12-24T08:{number:02}:00Z", "name": file, "html_url": f"https://example.org/run-{number}"}


class Runs(unittest.TestCase):
    def ask(self, runs, jobs, **more):
        """(exit code, what is printed) for these runs at the head; jobs: {run id: its jobs}."""
        def pages(path):
            if "/jobs?" in path:
                return [{"jobs": jobs[int(path.split("/")[-2])]}]
            self.assertIn(f"head_sha={HEAD}&", path)
            return [{"workflow_runs": runs}]
        with contextlib.redirect_stdout(io.StringIO()) as out:
            return R.main(["o/r", HEAD], more.get("pages", pages)), out.getvalue()

    def test_a_red_run_beside_ci_ok_holds(self):
        """#1652 and #1645 landed while programs and proofs of other workflows were red."""
        code, said = self.ask([run(1)], {1: [job("programs", "failure"), job("gate")]})
        self.assertEqual(code, 1)
        self.assertIn("red: rattle-programs.yml, programs: https://example.org/programs", said)
        self.assertNotIn("gate", said)
        for end in ("timed_out", "cancelled", "startup_failure"):
            self.assertEqual(self.ask([run(1, end)], {1: [job("programs", end)]})[0], 1, end)
        # A run that could not even start its jobs.
        self.assertEqual(self.ask([run(1, "startup_failure")], {1: []})[0], 1)

    def test_green_runs_and_the_required_checks_own_hold_nothing(self):
        runs = [run(1, "success"), run(2, "skipped", file="landing.yml"), run(3, file="antt.yml"),
                run(4, file="trusted-base.yml"), run(5, event="push", file="x.yml")]
        self.assertEqual(self.ask(runs, {}), (0, ""))
        self.assertEqual(self.ask([], {}), (0, ""))

    def test_a_run_that_is_still_going_is_waited_for(self):
        for status in ("in_progress", "queued"):
            code, said = self.ask([run(1, None, status=status)], {1: [job("programs", None, status)]})
            self.assertEqual((code, said.split(":")[0]), (3, "going"))
        # Its first jobs are there and passed, the next ones do not exist yet; or none does.
        self.assertEqual(self.ask([run(1, None, status="in_progress")], {1: [job("gate")]})[0], 3)
        self.assertEqual(self.ask([run(1, None, status="queued")], {1: []})[0], 3)
        # A first pull request waits until a maintainer lets it run.
        self.assertEqual(self.ask([run(1, "action_required")], {1: []})[0], 3)

    def test_a_job_without_a_machine_is_named_and_holds_nothing(self):
        code, said = self.ask([run(1, "cancelled")], {1: [job("programs", "cancelled", machine=False)]})
        self.assertEqual((code, said.split(":")[0]), (0, "no machine"))
        mac = job("programs (Mac)", None, "queued", machine=False, labels=["macos-15"])
        self.assertEqual(self.ask([run(1, None, status="queued")], {1: [mac]})[0], 0)

    def test_an_advisory_job_holds_nothing(self):
        for name in R.ADVISORY:
            self.assertEqual(self.ask([run(1)], {1: [job(name, "failure")]}), (0, ""))

    def test_a_job_that_passed_in_a_run_started_by_hand_counts(self):
        runs = [run(2, "success", "workflow_dispatch"), run(1)]
        self.assertEqual(self.ask(runs, {1: [job("programs", "failure")], 2: [job("programs")]})[0], 0)
        # But only the jobs that it ran, and only when it passed.
        for second in (job("another"), job("programs", "skipped"), job("programs", "failure"),
                       job("programs", "cancelled", machine=False)):
            self.assertEqual(self.ask(runs, {1: [job("programs", "failure")], 2: [second]})[0], 1, second)
        # A newer failure counts as well.
        self.assertEqual(self.ask([run(1, "success"), run(2, event="workflow_dispatch")],
                                  {1: [job("programs")], 2: [job("programs", "failure")]})[0], 1)

    def test_a_workflow_that_no_pull_request_started_is_not_asked_for(self):
        self.assertEqual(self.ask([run(1, event="workflow_dispatch", file="bootstrap.yml")], {}), (0, ""))

    def test_what_cannot_be_read_is_not_free(self):
        def down(path):
            raise ValueError("no answer")
        self.assertEqual(self.ask([], {}, pages=down)[0], 2)
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(R.main(["o/r"]), 2)

    def test_it_waits_until_the_last_one_has_ended(self):
        ends, slept = [None, None, "success"], []
        with contextlib.redirect_stdout(io.StringIO()):
            code = R.main(["o/r", HEAD, "--wait"], lambda path: [{"jobs": [job("programs", None, "in_progress")]}] if "/jobs?" in path
                          else [{"workflow_runs": [run(1, ends.pop(0), status="x")]}], slept.append)
        self.assertEqual((code, len(slept), ends), (0, 2, []))
        # It gives up in the end, and that is no pass.
        ticks = iter(range(0, 10 ** 6, 3600))
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(R.main(["o/r", HEAD, "--wait"], lambda path: [{"jobs": []}] if "/jobs?" in path
                                    else [{"workflow_runs": [run(1, None, status="queued")]}], slept.append, lambda: next(ticks)), 3)


if __name__ == "__main__":
    unittest.main()
