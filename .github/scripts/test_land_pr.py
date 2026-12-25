"""tools/maintainer/land-pr.sh checks the reviewed commit before it runs anything from the PR."""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MAINTAINER = ROOT / "tools/maintainer"
LAND = MAINTAINER / "land-pr.sh"
sys.path.insert(0, str(MAINTAINER))
import ci_ok  # noqa: E402
from test_tree_checks import with_one_check  # noqa: E402


class Order(unittest.TestCase):
    def test_reviewed_head_is_checked_before_any_pr_code_runs(self):
        text = LAND.read_text(encoding="utf-8")
        check = text.index('"$reviewed^{commit}"')
        switch = text.index('git switch -q "land-$pr"')
        runs = [m.start() for m in re.finditer(r"^\s*(python3|bash|sh|tools/|\./|\.github/)", text, re.M)
                if m.start() > switch]
        self.assertTrue(runs)
        self.assertLess(check, min(runs))

    def test_generated_conflicts_resolve_themselves(self):
        text = LAND.read_text(encoding="utf-8")
        block = text[text.index("if ! git merge -q --no-edit origin/main; then"):]
        block = block[:block.index("\nfi\n")]
        self.assertNotIn("FORK-CHANGES.md", text)
        self.assertIn("grep -vxF -e FORK-CHANGES.yaml -e MISTAKES.yaml -e REDTEST-CHECKLIST.yaml", block)
        # The merge bot tells an author that these, and no others, need no move of theirs.
        import automerge_gate
        self.assertIn("grep -vxF " + " ".join("-e " + name for name in automerge_gate.SELF_MERGING) + " ", block)
        self.assertIn("mistakes.py --resolve\n    git add MISTAKES.yaml", block)
        self.assertIn("redtest_checklist.py", block)
        # Keeping both sides of a rewritten row leaves its old reasons twice; --tidy says each once.
        self.assertLess(block.index("def keep_both"), block.index("fork_changes.py --tidy"))
        self.assertLess(block.index("fork_changes.py --tidy"), block.index("git add FORK-CHANGES.yaml"))

    def test_the_site_paths_are_the_same_set_as_the_pages_workflow(self):
        """Every input pages.yml builds the page from must also make land-pr.sh publish it."""
        text = LAND.read_text(encoding="utf-8")
        found = re.search(r"^page_paths='([^']+)'$", text, re.M)
        self.assertIsNotNone(found, "land-pr.sh has no page_paths pattern")
        pattern = found.group(1)
        self.assertIn('git diff --name-only "$main_before" HEAD | grep -qE "$page_paths"', text)
        workflow = (ROOT / ".github/workflows/pages.yml").read_text(encoding="utf-8")
        paths = json.loads(re.search(r"^    paths: (\[.*\])$", workflow, re.M).group(1))
        for glob in paths:
            with self.subTest(glob=glob):
                self.assertIsNotNone(re.search(pattern, glob.replace("**", "x/y")), glob)
        for other in ("README.md", ".github/scripts/other.py", ".github/workflows/check.yml",
                      "tools/site-stats/other.json", "FUNCTIONALITY-CHECKLIST.yaml.bak", "sitewide/x"):
            with self.subTest(other=other):
                self.assertIsNone(re.search(pattern, other), other)


def check(conclusion, status="completed", number=1, app=ci_ok.ACTIONS, name="ci-ok"):
    return {"id": number, "name": name, "status": status, "conclusion": conclusion, "app": {"id": app}}


class Verdict(unittest.TestCase):
    def test_only_a_success_of_the_newest_run_passes(self):
        self.assertEqual(ci_ok.verdict([check("success")]), "passed")
        self.assertEqual(ci_ok.verdict([check("success"), check("failure", number=2)]), "failed")
        self.assertEqual(ci_ok.verdict([check("failure"), check("success", number=2)]), "passed")
        for ended in ("failure", "cancelled", "skipped", "timed_out", "neutral", "action_required"):
            self.assertEqual(ci_ok.verdict([check(ended)]), "failed", ended)

    def test_no_verdict_is_never_a_pass(self):
        self.assertEqual(ci_ok.verdict([]), "pending")
        self.assertEqual(ci_ok.verdict([check(None, "queued")]), "pending")
        self.assertEqual(ci_ok.verdict([check("success", app=1)]), "pending")
        self.assertEqual(ci_ok.verdict([check("success", name="repo checks")]), "pending")

    def test_it_waits_for_the_verdict_and_gives_up_in_the_end(self):
        answers = [[], [check(None, "in_progress")], [check("success")]]
        self.assertEqual(ci_ok.main(["a" * 40, "--wait"], lambda *_: answers.pop(0), lambda _: None), 0)
        ticks = iter(range(0, 10 ** 6, 3600))
        self.assertEqual(ci_ok.main(["a" * 40, "--wait"], lambda *_: [], lambda _: None, lambda: next(ticks)), 2)

    def test_another_check_is_asked_by_its_name(self):
        asked = []
        both = [check("success"), check("failure", number=2, name="trusted-base")]
        self.assertEqual(ci_ok.main(["a" * 40, "--check", "trusted-base"], lambda *a: asked.append(a) or both), 1)
        self.assertEqual(asked, [("a" * 40, "trusted-base")])

    def test_a_failed_check_is_started_once_more_and_only_its_new_run_counts(self):
        """trusted-base fails on the owner's paths until the approval is on the commit."""
        red = check("failure", number=5, name="trusted-base")
        for end, code in (("success", 0), ("failure", 1)):
            answers = [[red], [red], [red, check(None, "queued", 6, name="trusted-base")],
                       [red, check(end, number=6, name="trusted-base")]]
            again = []
            got = ci_ok.main(["a" * 40, "--check", "trusted-base", "--rerun", "--wait"],
                             lambda *_: answers.pop(0), lambda _: None, rerun=again.append)
            self.assertEqual((got, again), (code, [red]), end)
        # Without --rerun nothing is started, and the failure stands.
        self.assertEqual(ci_ok.main(["a" * 40, "--wait"], lambda *_: [check("failure")], rerun=again.append), 1)
        self.assertEqual(len(again), 1)

    def test_an_answer_github_did_not_give_is_no_pass(self):
        def down(*_):
            raise OSError("no network")
        self.assertEqual(ci_ok.main(["a" * 40], down), 2)


GH = """#!/bin/sh
echo "$*" >> "$GH_LOG"
case "$*" in
  *headRefName*) echo "OPEN openrattleorg rattle topic" ;;
  *mergeCommit*) git rev-parse origin/main ;;
  *pulls/7/reviews*) echo "[${REVIEWS:-[]}]" ;;
  *issues/7/timeline*) echo '[[]]' ;;
  *context=owner-approved*) sh -c "${MEANWHILE:-:}" ;;
  *compare/*) echo '[{"total_commits": 0, "commits": []}]' ;;
  *--slurp*pulls/7) echo '[{"user": {"login": "author"}, "base": {"sha": "0"}}]' ;;
  *actions/jobs/*/rerun*) : > "$GH_LOG.again" ;;
  *actions/runs[?]head_sha*) echo '[{"workflow_runs": '"${RUNS:-[]}"'}]' ;;
  *actions/runs/5/jobs*) echo '[{"jobs": [{"name": "programs", "status": "completed", "conclusion": "failure", "steps": [1], "html_url": "u"}]}]' ;;
  *check-runs*) sha=${2#*commits/}; sha=${sha%%/*}; name=${2#*check_name=}; name=${name%%&*}
    case "$GREEN" in *"$sha"*|all) end=success ;; *) end=failure ;; esac
    [ "$name" = trusted-base ] && end=${TRUSTED:-success}
    id=1; [ -f "$GH_LOG.again" ] && id=2
    echo '{"check_runs": [{"id": '$id',  "name": "'$name'", "status": "completed", "conclusion": "'$end'", "app": {"id": 15368}}]}' ;;
esac
"""


class Landing(unittest.TestCase):
    """land-pr.sh itself, on a small repository, with a gh that answers from the environment."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.top = Path(folder.name)
        self.work, hub = self.top / "work", self.top / "hub.git"
        (self.top / "bin").mkdir()
        (self.top / "bin/gh").write_text(GH)
        (self.top / "bin/gh").chmod(0o755)
        self.log = self.top / "gh.log"
        self.env = dict(
            os.environ, PATH=f"{self.top / 'bin'}:{os.environ['PATH']}", GH_LOG=str(self.log),
            GIT_CONFIG_GLOBAL=str(self.top / "gitconfig"), GIT_CONFIG_SYSTEM=os.devnull)
        (self.top / "gitconfig").write_text(
            "[user]\n\tname = t\n\temail = t@example.org\n[init]\n\tdefaultBranch = main\n"
            f'[url "{hub}"]\n\tinsteadOf = https://github.com/openrattleorg/rattle.git\n'
            f"\tinsteadOf = https://github.com/anthropics/rattle.git\n")
        self.git("init", "-q", "--bare", str(hub), cwd=self.top)
        self.git("init", "-q", str(self.work), cwd=self.top)
        for name in re.findall(r"\.github/scripts/(\w+\.py)", LAND.read_text()):
            self.put(f".github/scripts/{name}", "")
        self.put("tools/maintainer/land-pr.sh", LAND.read_text())
        shutil.copy2(MAINTAINER / "ci_ok.py", self.work / "tools/maintainer/ci_ok.py")
        for name in ("keep_both.py", "review_hold.py", "red_runs.py"):
            shutil.copy2(MAINTAINER.parents[1] / ".github/scripts" / name, self.work / ".github/scripts" / name)
        self.put("MAINTAINERS", "Core maintainers: @Ann @Bo\n")
        for name in ("FUNCTIONALITY-CHECKLIST.yaml", "REDTEST-CHECKLIST.yaml", "a"):
            self.put(name, "1\n")
        self.git("remote", "add", "origin", "https://github.com/openrattleorg/rattle.git")
        self.commit("main")
        self.git("push", "-q", "origin", "main")
        self.git("switch", "-q", "-c", "topic")
        self.put("b", "1\n")
        self.reviewed = self.commit("topic")
        self.git("push", "-q", "origin", "topic")
        self.git("switch", "-q", "main")

    def put(self, name, text):
        (self.work / name).parent.mkdir(parents=True, exist_ok=True)
        (self.work / name).write_text(text)

    def git(self, *args, cwd=None):
        return subprocess.run(["git", *args], cwd=cwd or self.work, env=self.env, check=True,
                              capture_output=True, text=True).stdout.strip()

    def commit(self, message):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)
        return self.git("rev-parse", "HEAD")

    def move_main(self):
        self.put("c", "1\n")
        self.commit("main moved")
        self.git("push", "-q", "origin", "main")

    def land(self, green, **more):
        out = subprocess.run(["bash", "tools/maintainer/land-pr.sh", "7", "--reviewed", self.reviewed], cwd=self.work,
                             env=dict(self.env, GREEN=green, CI_OK_EVERY="0", **more),
                             capture_output=True, text=True, timeout=120)
        calls = self.log.read_text().splitlines()
        self.calls = calls
        # Every way a pull request can be merged, so a new way cannot slip past the tests.
        merges = [c for c in calls if re.search(r"\bpr merge\b|/merge\b|enqueuePullRequest|mergePullRequest", c)]
        return out, merges

    def test_a_red_commit_is_never_merged(self):
        """#1127 and #1129 were merged 5 seconds after the push, and every pull request failed with main."""
        out, merges = self.land(green="none")
        self.assertEqual(merges, [], out.stderr)
        self.assertEqual(out.returncode, 1, out.stderr)
        self.assertIn("is not merged", out.stderr)
        self.assertEqual(self.git("branch", "--list", "land-*"), "")

    def test_a_red_run_of_another_workflow_stops_the_landing(self):
        """#1652 and #1645 landed while programs and proofs beside ci-ok were red."""
        out, merges = self.land(green="all", RUNS='[{"id": 5, "event": "pull_request", "path": ".github/workflows/x.yml",'
                                ' "status": "completed", "conclusion": "failure", "run_started_at": "2026-12-24T08:00:00Z"}]')
        self.assertEqual((merges, out.returncode), ([], 1), out.stderr)
        self.assertIn("red: x.yml, programs: u", out.stderr)

    def test_the_other_runs_are_waited_for_before_trusted_base_is_asked(self):
        self.land(green="all")
        runs = [n for n, c in enumerate(self.calls) if "actions/runs?head_sha" in c]
        asked = [n for n, c in enumerate(self.calls) if "check_name=trusted-base" in c]
        self.assertEqual(len(runs), 1)
        self.assertLess(runs[0], min(asked))

    def both_change(self, path, base, mine, yours):
        """The pull request and main each change path, which the commit before both already has."""
        self.git("switch", "-q", "main")
        self.put(path, base)
        self.commit("a list")
        self.git("push", "-q", "origin", "main")
        self.git("switch", "-q", "topic")
        self.git("merge", "-q", "main", "-m", "main")
        self.put(path, mine)
        self.reviewed = self.commit("mine")
        self.git("push", "-q", "origin", "topic")
        self.git("switch", "-q", "main")
        self.put(path, yours)
        self.commit("yours")
        self.git("push", "-q", "origin", "main")

    def test_rows_that_both_sides_add_need_no_person(self):
        """cloud-save waited five hours for one row beside another."""
        self.both_change("stack/test.sh", "a\nz\n", "a\nmine\nz\n", "a\nyours\nz\n")
        out, merges = self.land(green="all")
        self.assertEqual((out.returncode, len(merges)), (0, 1), out.stderr)
        self.git("fetch", "-q", "origin", "topic")
        self.assertEqual(self.git("show", "FETCH_HEAD:stack/test.sh"), "a\nmine\nyours\nz")

    def test_a_row_that_both_sides_change_waits_for_a_person(self):
        self.both_change("stack/test.sh", "a\nz\n", "mine\nz\n", "yours\nz\n")
        out, merges = self.land(green="all")
        self.assertEqual((merges, out.returncode), ([], 1), out.stderr)
        self.assertIn("resolve these by hand", out.stderr)
        self.assertEqual(self.git("ls-remote", "origin", "topic").split()[0], self.reviewed)

    def test_a_green_commit_is_merged_at_that_commit(self):
        out, merges = self.land(green="all")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(len(merges), 1)
        self.assertIn(f"pulls/7/merge -f sha={self.reviewed}", merges[0])

    def test_a_green_reviewed_commit_lands_without_a_new_push(self):
        self.move_main()
        out, merges = self.land(green=self.reviewed)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn(f"pulls/7/merge -f sha={self.reviewed}", merges[0])
        self.assertEqual(self.git("ls-remote", "origin", "topic").split()[0], self.reviewed)

    def test_a_new_merge_with_main_waits_for_its_own_verdict(self):
        self.move_main()
        out, merges = self.land(green="none")
        self.assertEqual(merges, [], out.stderr)
        self.assertNotEqual(self.git("ls-remote", "origin", "topic").split()[0], self.reviewed)

    REQUEST = ('[{"id": 5, "user": {"login": "Ann"}, "state": "CHANGES_REQUESTED", "commit_id": "0123456789",'
               ' "submitted_at": "2026-12-01T10:00:00Z", "body": ""}]')

    def test_standing_request_stops_the_merge_call(self):
        out, merges = self.land(green="all", REVIEWS=self.REQUEST)
        self.assertEqual((merges, out.returncode), ([], 1), out.stderr)
        self.assertIn("held: @Ann asked for changes (review 5 at 0123456)", out.stderr)
        self.assertEqual(self.git("branch", "--list", "land-*"), "")
        # What GitHub does not answer is no yes either.
        self.assertEqual(self.land(green="all", REVIEWS="no")[1], [])

    def test_reviews_are_read_after_the_checks_and_before_the_merge(self):
        out, merges = self.land(green="all")
        self.assertEqual(out.returncode, 0, out.stderr)
        reads = [n for n, c in enumerate(self.calls) if "pulls/7/reviews" in c]
        checks = [n for n, c in enumerate(self.calls) if "check-runs" in c]
        self.assertEqual(reads, [self.calls.index(merges[0]) - 1])
        self.assertLess(max(checks), reads[0])

    def test_roles_are_read_from_main_and_not_from_the_pull_request(self):
        self.git("switch", "-q", "topic")
        self.put("MAINTAINERS", "Core maintainers: @Bo\n")
        self.reviewed = self.commit("Ann is gone")
        self.git("push", "-q", "origin", "topic")
        self.git("switch", "-q", "main")
        out, merges = self.land(green="all", REVIEWS=self.REQUEST)
        self.assertEqual((merges, out.returncode), ([], 1), out.stderr)

    def test_main_that_moved_while_the_checks_ran_is_checked_with_the_pull_request(self):
        """#1583 and #1608 were green apart; together they made main red (MISTAKES: green-apart-red-together)."""
        with_one_check(self.work)   # refuses a tree with both b, which the pull request has, and c
        self.commit("the check")
        self.git("push", "-q", "origin", "main")
        self.git("switch", "-q", "topic")
        self.git("merge", "-q", "main", "-m", "main")
        self.reviewed = self.git("rev-parse", "HEAD")
        self.git("push", "-q", "origin", "topic")
        self.git("switch", "-q", "main")
        other = self.top / "other"
        self.git("clone", "-q", "https://github.com/openrattleorg/rattle.git", str(other), cwd=self.top)
        push = "cd '%s' && git pull -q && echo 1 > %s && git add -A && git commit -qm more && git push -q origin main"
        # A change to main that goes well with it holds nothing up.
        out, merges = self.land(green="all", MEANWHILE=push % (other, "d"))
        self.assertEqual((len(merges), out.returncode), (1, 0), out.stderr)
        self.log.unlink()
        out, merges = self.land(green="all", MEANWHILE=push % (other, "c"))
        self.assertEqual((merges, out.returncode), ([], 1), out.stderr)
        self.assertIn("FAILED   not both", out.stderr)
        self.assertIn("main moved", out.stderr)
        self.assertEqual(self.git("branch", "--list", "land-*"), "")

    def test_no_landing_merges_with_administrator_rights(self):
        """22 of 60 merges passed a red or missing ci-ok this way (MISTAKES: admin-merge-skips-every-check)."""
        self.assertNotIn("--admin", re.sub(r"(?m)^\s*#.*$", "", LAND.read_text()))
        out, merges = self.land(green="all")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertFalse([c for c in self.calls if "--admin" in c or c.startswith("pr merge")], self.calls)

    def test_the_owners_approval_is_recorded_on_the_exact_commit_before_the_merge(self):
        out, merges = self.land(green="all")
        said = [n for n, c in enumerate(self.calls) if f"statuses/{self.reviewed}" in c and "context=owner-approved" in c]
        self.assertEqual(len(said), 1, self.calls)
        self.assertLess(said[0], self.calls.index(merges[0]))

    def test_a_red_trusted_base_is_started_once_more_and_never_merged(self):
        out, merges = self.land(green="all", TRUSTED="failure")
        self.assertEqual((merges, out.returncode), ([], 1), out.stderr)
        self.assertEqual(len([c for c in self.calls if "actions/jobs/1/rerun" in c]), 1, self.calls)


if __name__ == "__main__":
    unittest.main()
