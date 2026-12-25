"""Tests for trusted_base.py: which paths are trusted, and what counts as a reason."""
import os
import unittest

import trusted_base as T
from test_automerge_gate import Repo, criss_cross, git

PATS = T.patterns("* @o\n/antt/kernels/ @o\n/antt/devloop.sh @o\n**/lean-toolchain @o\n**/third_party/ @o\n/.github/ @o\n")


class Paths(unittest.TestCase):
    def test_trusted(self):
        for path in ("antt/kernels/a.rs", "antt/devloop.sh", "x86-model/lean-toolchain", "lean-toolchain",
                     "rattle/third_party/x/y", "third_party/z", ".github/workflows/a.yml"):
            self.assertTrue(T.trusted(path, PATS), path)

    def test_not_trusted(self):
        for path in ("antt/devloop.sh.bak", "antt/kernelsX/a", "x/lean-toolchain.txt", "my_third_party/a",
                     "stack/ui/src/lib.rs", "github/a", "antt/docs/kernels/a.md"):
            self.assertFalse(T.trusted(path, PATS), path)

    def test_the_real_list_reads(self):
        self.assertIn("/antt/kernels/", T.patterns())

    def test_what_decides_which_tests_of_the_stack_run_is_trusted(self):
        """test.sh and rattle.sh run the tests; reach.sh says for both which crates a planted bug builds again."""
        for path in ("stack/test.sh", "stack/reach.sh", "stack/rattle.sh", "stack/controls.py"):
            self.assertTrue(T.trusted(path, T.patterns()), path)


class FailsClosed(unittest.TestCase):
    def test_unknown_pattern_forms_are_refused(self):
        for bad in ("*.rs", "docs", "/antt/crates/antt-*/", "antt/lib/", "/a/[ab]/"):
            with self.assertRaises(T.BadPattern, msg=bad):
                T.patterns(f"{bad} @o\n")


class Reasons(unittest.TestCase):
    def test_text_counts(self):
        self.assertTrue(T.soundness_text("## Soundness\nThe kernel is unchanged.\n## Other\n"))

    def test_missing_empty_or_comment_only_does_not(self):
        for body in ("", "## Summary\nx", "## Soundness\n\n## Next\ny", "## Soundness\n<!-- say why -->\n"):
            self.assertFalse(T.soundness_text(body), body)


class MergeResult(unittest.TestCase):
    def test_a_revert_hidden_by_two_merge_bases_is_seen(self):
        repo = Repo()
        self.addCleanup(repo.tmp.cleanup)
        core = criss_cross(repo.dir)
        self.assertIn(core, T.changed_files("main", "evil", cwd=repo.dir))

    def test_a_conflict_is_refused(self):
        repo = Repo()
        self.addCleanup(repo.tmp.cleanup)
        git(repo.dir, "checkout", "-q", "-b", "x", "main")
        repo.write("docs/guide.md", "x\n")
        git(repo.dir, "commit", "-qam", "x")
        git(repo.dir, "checkout", "-q", "main")
        repo.write("docs/guide.md", "y\n")
        git(repo.dir, "commit", "-qam", "y")
        self.assertIsNone(T.changed_files("main", "x", cwd=repo.dir))


if __name__ == "__main__":
    unittest.main()


class CoreSelfMerge(unittest.TestCase):
    CO = ("* @o\n/docs/\n/stack/\n/antt/kernels/ @o @openrattleorg/core-maintainers\n"
          "/antt/kernels/build.rs @o\n/.github/ @o\n/tools/ @o\n")

    def test_core_and_open_paths_are_the_core_maintainers_to_merge(self):
        self.assertEqual(T.owner_only(["antt/kernels/a.rs", "stack/x.rs", "docs/a.md"], self.CO), [])

    def test_the_owners_paths_stay_the_owners(self):
        files = [".github/workflows/a.yml", "tools/x.py", "README.md", "antt/kernels/build.rs", "antt/kernels/b.rs"]
        self.assertEqual(T.owner_only(files, self.CO), files[:4])

    def test_prose_lines_are_the_core_teams_and_not_trusted(self):
        co = self.CO + "/README.md @o @openrattleorg/core-maintainers # prose\n/.github/a.md @o @openrattleorg/core-maintainers # prose\n"
        self.assertEqual(T.owner_only(["README.md", ".github/a.md", ".github/workflows/a.yml"], co),
                         [".github/workflows/a.yml"])
        pats = T.patterns(co)
        self.assertNotIn("/README.md", pats)
        self.assertFalse(T.trusted("README.md", pats))
        self.assertIn("/antt/kernels/", pats)

    def test_the_real_prose_lines_leave_workflows_the_owners(self):
        self.assertEqual(T.owner_only(["CONTRIBUTING.yaml", "antt/README.md", "AGENTS.md", ".github/workflows/a.yml",
                                       ".github/CODEOWNERS", ".github/pull_request_template.md"]),
                         [".github/workflows/a.yml", ".github/CODEOWNERS"])

    def test_the_front_pages_are_the_owners(self):
        # Pull request 963 rewrote both, and a core maintainer could merge it alone.
        files = ["README.md", "site/index.html", "site/llms.txt", "site/_headers", "site/support.json"]
        self.assertEqual(T.owner_only(files), files)

    def test_a_design_note_waits_for_a_person(self):
        # The merge bot lands only paths with no owner. It merged an RFC before its question was answered.
        self.assertTrue(T.owners("rfcs/0000-a.md"))
        self.assertEqual(T.owner_only(["rfcs/0000-a.md"]), [])

    def test_core_maintainers_may_merge_everything_that_cannot_take_the_repo_over(self):
        self.assertEqual(T.owner_only(["antt/third_party/x.rs", "rattle/library/third_party/std/a.rt",
                                       "ptx-model/a.lean", "win-model/win-user/b.lean", "NAMING.yaml",
                                       "MISTAKES.yaml", "arm64-model/a.lean", "rattle/compiler/x.rt"]), [])

    def test_what_could_take_the_repo_over_stays_the_owners(self):
        # The org can be taken only through the workflows' secrets and rules, code run with the owner's
        # login, or the list of who is core; everything else is the core team's (owner, 21 Dec 2026).
        files = ["MAINTAINERS", "tools/maintainer/land-pr.sh", "tools/hooks/pre-commit", ".github/CODEOWNERS",
                 ".github/workflows/ci.yml", ".github/scripts/trusted_base.py"]
        self.assertEqual(T.owner_only(files), files)

    def test_what_cannot_take_the_org_over_is_the_core_teams(self):
        files = ["AGENTS.md", "CLAUDE.md", "SECURITY.yaml", "LICENSE", "NOTICE", "skills/a/SKILL.md",
                 "antt/Cargo.lock", "antt/rust-toolchain.toml", "antt/devloop.sh", "rattle/bazel/a.bzl",
                 "x86-model/lakefile.lean", "win-model/win-user/lean/lean-toolchain", "win-model/new.antt"]
        self.assertEqual(T.owner_only(files), [])

    def judged(self, files, statuses, body="## Soundness\nfine\n", author="noler-projects", holds=0, proofs=0, runs=0):
        """trusted_base.main() for a PR that changes `files` and whose head has `statuses`."""
        import io, contextlib
        saved = (T.changed_files, T.commit), os.environ.get("PR_AUTHOR"), os.environ.get("PR_BODY")
        T.changed_files, T.commit = lambda base, head: files, lambda rev: "a" * 40
        os.environ["PR_BODY"], os.environ["PR_AUTHOR"] = body, author
        try:
            with contextlib.redirect_stdout(io.StringIO()) as out:
                return T.main(["HEAD", "HEAD"], statuses=lambda sha: statuses,
                              holds=lambda head: holds, proofs=lambda base, head: proofs,
                              runs=lambda head: runs), out.getvalue()
        finally:
            T.changed_files, T.commit = saved[0]
            for k, v in (("PR_AUTHOR", saved[1]), ("PR_BODY", saved[2])):
                os.environ.pop(k, None) if v is None else os.environ.__setitem__(k, v)

    @staticmethod
    def status(state="success", by=T.OWNER_ID, context=T.APPROVAL):
        return {"context": context, "state": state, "creator": {"id": by}}

    def test_the_owners_paths_fail_whoever_wrote_the_pr(self):
        # A core maintainer may merge any PR, so a second account's PR (or a push to the owner's own PR)
        # must fail as well: the author is never consulted.
        for author in ("noler-projects", "AlxcBTW", "a-new-account", ""):
            code, out = self.judged([".github/workflows/ci.yml"], [], author=author)
            self.assertEqual(code, 1, author)
            self.assertIn("owner's alone, whoever wrote the PR", out)

    def test_the_owners_approval_of_the_exact_commit_passes_the_owners_paths(self):
        code, out = self.judged([".github/workflows/ci.yml", "tools/x.sh"], [self.status()], body="")
        self.assertEqual(code, 0, out)

    def test_an_approval_by_anyone_but_the_owner_counts_for_nothing(self):
        # 41898282 is github-actions[bot]: what a workflow's own token would post.
        for by in (41898282, 1, None):
            self.assertEqual(self.judged(["tools/x.sh"], [self.status(by=by)])[0], 1, by)
        self.assertEqual(self.judged(["tools/x.sh"], [{"context": T.APPROVAL, "state": "success"}])[0], 1)
        self.assertEqual(self.judged(["tools/x.sh"], [self.status(context="ci-ok")])[0], 1)

    def test_the_owner_takes_an_approval_back_with_a_newer_status(self):
        # GitHub lists the newest status first.
        self.assertEqual(self.judged(["tools/x.sh"], [self.status("failure"), self.status()])[0], 1)
        self.assertEqual(self.judged(["tools/x.sh"], [self.status(), self.status("failure")])[0], 0)
        self.assertEqual(self.judged(["tools/x.sh"], [self.status(by=7, state="failure"), self.status()])[0], 0)

    def test_an_approval_does_not_excuse_the_rest_of_the_trusted_base(self):
        files = ["tools/x.sh", "antt/kernels/a.rs"]
        self.assertEqual(self.judged(files, [self.status()], body="")[0], 1)
        self.assertEqual(self.judged(files, [self.status()])[0], 0)

    def test_standing_request_fails_the_required_check(self):
        for files, statuses in ((["docs/a.md"], []), (["tools/x.sh"], [self.status()]), (["antt/kernels/a.rs"], [])):
            self.assertEqual(self.judged(files, statuses)[0], 0, files)
            self.assertEqual(self.judged(files, statuses, holds=1)[0], 1, files)

    def test_a_missing_proof_run_fails_the_required_check(self):
        for files, statuses in ((["rattle/library/std/src/fs.rt"], []), (["tools/x.sh"], [self.status()])):
            self.assertEqual(self.judged(files, statuses)[0], 0, files)
            self.assertEqual(self.judged(files, statuses, proofs=1)[0], 1, files)

    def test_the_proof_runs_of_the_pull_request_in_the_environment_are_read(self):
        import contextlib, io
        from unittest import mock
        for answer, code in ((0, 0), (1, 1), (2, 1)):
            with mock.patch.object(T.landing_proofs, "main", return_value=answer) as asked, \
                    mock.patch.object(T, "changed_files", return_value=["antt/lib/a.antt"]), \
                    mock.patch.object(T, "merged_tree", return_value="c" * 40), \
                    mock.patch.dict(os.environ, PR="7", GH_REPO="o/r", PR_BODY="## Soundness\nfine\n"), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(T.unproved("b" * 40, "a" * 40), code)
            asked.assert_called_once_with("o/r", "main", "b" * 40, "a" * 40, "c" * 40, ["antt/lib/a.antt"], "fine")

    def test_a_red_run_of_another_workflow_fails_the_required_check(self):
        for files, statuses in ((["stack/crypto/src/aes.rt"], []), (["tools/x.sh"], [self.status()])):
            self.assertEqual(self.judged(files, statuses)[0], 0, files)
            self.assertEqual(self.judged(files, statuses, runs=1)[0], 1, files)

    def test_the_other_runs_of_the_pull_request_in_the_environment_are_read(self):
        import contextlib, io
        from unittest import mock
        for answer, code in ((0, 0), (1, 1), (2, 1), (3, 1)):
            with mock.patch.object(T.red_runs, "main", return_value=answer) as asked, \
                    mock.patch.dict(os.environ, PR="7", GH_REPO="o/r"), contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(T.other_runs("a" * 40), code)
            asked.assert_called_once_with(["o/r", "a" * 40])
            # An author whose checks are only not ready yet reads that nothing is wrong.
            self.assertEqual("Nothing is wrong" in out.getvalue(), answer == 3)

    def test_the_workflow_may_read_the_proof_runs(self):
        text = (T.ROOT / ".github/workflows/trusted-base.yml").read_text()
        self.assertIn("\n  actions: read\n", text[text.index("\npermissions:"):text.index("\nconcurrency:")])

    def test_the_reviews_of_the_pull_request_in_the_environment_are_read(self):
        import contextlib, io
        from unittest import mock
        for answer, code in ((0, 0), (1, 1), (2, 1)):
            with mock.patch.object(T.review_hold, "main", return_value=answer) as asked, \
                    mock.patch.dict(os.environ, PR="7", GH_REPO="o/r"), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(T.review_holds("a" * 40), code)
            asked.assert_called_once_with(["o/r", "7", "a" * 40, str(T.ROOT / "MAINTAINERS")])

    def test_the_workflow_names_the_pull_request_and_runs_on_a_review(self):
        text = (T.ROOT / ".github/workflows/trusted-base.yml").read_text()
        self.assertRegex(text, r"pull_request_review:\n    types: \[submitted, dismissed\]")
        step = text[text.index("- name: A change to the trusted base says why"):]
        step = step[:step.index("- name:", 9)]
        for line in ("PR: ${{ github.event.pull_request.number || inputs.pr }}", "GH_REPO: ${{ github.repository }}"):
            self.assertIn(line, step)
        job = text[text.index("\njobs:"):text.index("    steps:")]
        self.assertNotIn("if:", job)  # a skipped required check counts as passed

    def test_the_core_list_is_read_from_maintainers(self):
        self.assertEqual(T.core_maintainers("x\nCore maintainers: @AlxcBTW @Bo\ny\n"), {"alxcbtw", "bo"})
        self.assertEqual(T.core_maintainers("nothing\n"), set())
        self.assertTrue(T.core_maintainers())
