# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Tests for review_hold.py: when a request for changes holds a pull request, and what ends it."""
import contextlib
import io
import subprocess
import tempfile
import unittest
import unittest.mock
from pathlib import Path

import review_hold as H

HEAD, OLD = "a" * 40, "b" * 40
CORE, OTHERS, OWNER = {"ann", "bo", "cy"}, {"noler-projects", "mia"}, "noler-projects"
ASKED = "2026-12-01T10:00:00Z"


def review(who, state, number=1, at=ASKED, head=OLD, body=""):
    return {"id": number, "user": {"login": who}, "state": state, "submitted_at": at, "commit_id": head, "body": body}


def again(who="Ann", at="2026-12-02T10:00:00Z"):
    return {"event": "review_requested", "requested_reviewer": {"login": who}, "created_at": at}


SAID = (f"Sets aside review 1 by @Ann at {OLD[:7]}.\n"
        f"Point 1: the loop never ends - answered at src/a.rs:12 in {HEAD[:7]}.\n"
        f"Point 2: no test - answered at tests/a.rs:3 in {HEAD[:7]}.\nHead: {HEAD}\n")
COVERS = ("I read all of it.\nCovers review 1:\nPoint 1: the loop never ends - answered at src/a.rs:12.\n"
          "Point 2: no test - answered at tests/a.rs:3.\n")
LATER = "2026-12-09T10:00:00Z"  # exactly WAIT_DAYS after again()


def dismissed(by="Bo", message=SAID, was="changes_requested", number=1):
    return {"event": "review_dismissed", "actor": {"login": by}, "created_at": LATER,
            "dismissed_review": {"review_id": number, "state": was, "dismissal_message": message}}


def held(reviews, events=(), side=("author",), head=HEAD, core=CORE):
    side = None if side is None else set(side)
    return [who for who, _, _ in H.standing(reviews, list(events), core, OTHERS, OWNER, side, head)]


class Request(unittest.TestCase):
    def test_request_from_core_maintainer_holds(self):
        for who in ("Ann", "Mia", "noler-projects"):
            self.assertEqual(held([review(who, "CHANGES_REQUESTED")], head=OLD), [who.lower()])
        (_, number, why), = H.standing([review("Ann", "CHANGES_REQUESTED")], [], CORE, OTHERS, OWNER, set(), HEAD)
        self.assertEqual(number, 1)
        self.assertIn("@Ann asked for changes (review 1 at bbbbbbb)", why)
        self.assertIn('approves aaaaaaa with "Covers review 1:"', why)

    def test_request_survives_a_new_head(self):
        self.assertEqual(held([review("Ann", "CHANGES_REQUESTED", head=OLD)], head=HEAD), ["ann"])

    def test_comment_review_does_not_end_a_request(self):
        self.assertEqual(held([review("Ann", "CHANGES_REQUESTED"), review("Ann", "COMMENTED", 2, LATER)]), ["ann"])

    def test_approval_by_same_reviewer_ends_it(self):
        both = [review("Ann", "CHANGES_REQUESTED"), review("Ann", "APPROVED", 2, LATER)]
        self.assertEqual(held(both), [])
        self.assertEqual(held(both + [review("Ann", "CHANGES_REQUESTED", 3, "2026-12-10T10:00:00Z")]), ["ann"])
        self.assertEqual(held([both[0], review("Bo", "APPROVED", 2, LATER)]), ["ann"])

    def test_an_approval_that_a_push_dismissed_still_ended_the_request(self):
        reviews = [review("Ann", "CHANGES_REQUESTED"), review("Ann", "DISMISSED", 2, LATER)]
        self.assertEqual(held(reviews, [dismissed("author", "", "approved", 2)]), [])

    def test_request_from_login_without_role_does_not_hold_and_is_reported(self):
        reviews = [review("Stranger", "CHANGES_REQUESTED")]
        self.assertEqual(held(reviews), [])
        line, = H.without_role(reviews, [], CORE, OTHERS, OWNER)
        self.assertIn("request from @stranger does not hold", line)
        self.assertEqual(H.without_role([review("Ann", "CHANGES_REQUESTED")], [], CORE, OTHERS, OWNER), [])

    def test_request_from_login_removed_from_maintainers_does_not_hold(self):
        reviews = [review("Ann", "CHANGES_REQUESTED")]
        self.assertEqual(held(reviews, core=CORE - {"ann"}), [])
        self.assertEqual(len(H.without_role(reviews, [], CORE - {"ann"}, OTHERS, OWNER)), 1)


class Dismissal(unittest.TestCase):
    GONE = [review("Ann", "DISMISSED")]

    def test_dismissal_that_answers_each_point_at_the_head_ends_it(self):
        self.assertEqual(held(self.GONE, [dismissed()]), [])
        self.assertEqual(held(self.GONE, [dismissed("noler-projects")]), [])

    def test_dismissal_by_author_side_is_ignored(self):
        self.assertEqual(held(self.GONE, [dismissed()], side=("author", "bo")), ["ann"])
        # GitHub did not list every commit, so nobody is known to be outside the author's side.
        self.assertEqual(held(self.GONE, [dismissed()], side=None), ["ann"])

    def test_dismissal_by_owner_on_owner_authored_pr_is_ignored(self):
        self.assertEqual(held(self.GONE, [dismissed("noler-projects")], side=("noler-projects",)), ["ann"])

    def test_dismissal_by_login_without_that_right_is_ignored(self):
        for by in ("stranger", "Mia"):
            self.assertEqual(held(self.GONE, [dismissed(by)]), ["ann"], by)

    def test_dismissal_without_review_id_points_or_head_is_ignored(self):
        lines = SAID.splitlines(True)
        for cut in range(len(lines)):
            if cut != 2:  # without its last point the message still counts 1, ...: the reader has to see that
                self.assertEqual(held(self.GONE, [dismissed(message="".join(lines[:cut] + lines[cut + 1:]))]),
                                 ["ann"], lines[cut])
        for message in ("", "answered", SAID.replace("review 1", "review 11"), SAID.replace("src/a.rs:12", "the code"),
                        "".join(lines[:1] + lines[3:])):
            self.assertEqual(held(self.GONE, [dismissed(message=message)]), ["ann"], message)
        self.assertEqual(held(self.GONE), ["ann"])  # and one that GitHub lists no event for

    def test_dismissal_naming_an_older_head_is_ignored(self):
        self.assertEqual(held(self.GONE, [dismissed()], head="c" * 40), ["ann"])
        self.assertEqual(held(self.GONE, [dismissed(message=SAID.replace(f"in {HEAD[:7]}", f"in {OLD[:7]}"))]), ["ann"])


class Substitute(unittest.TestCase):
    def one(self, who="Bo", at=LATER, head=HEAD, body=COVERS, events=(again(),), side=("author",)):
        return held([review("Ann", "CHANGES_REQUESTED"), review(who, "APPROVED", 2, at, head, body)], events, side)

    def test_substitute_that_covers_each_point_after_the_wait_ends_it(self):
        self.assertEqual(self.one(), [])

    def test_substitute_before_seven_days_does_not_count(self):
        self.assertEqual(H.WAIT_DAYS, 7)
        self.assertEqual(self.one(at="2026-12-09T09:59:59Z"), ["ann"])

    def test_substitute_without_a_re_request_does_not_count(self):
        self.assertEqual(self.one(events=()), ["ann"])
        self.assertEqual(self.one(events=[again("Cy")]), ["ann"])
        self.assertEqual(self.one(events=[again(at="2026-11-30T10:00:00Z")]), ["ann"])

    def test_substitute_at_older_head_does_not_count(self):
        self.assertEqual(self.one(head=OLD), ["ann"])

    def test_substitute_without_covers_line_does_not_count(self):
        for body in ("", "Looks good", COVERS.replace("review 1:", "review 12:"), "Covers review 1:\n",
                     COVERS.replace("tests/a.rs:3", "the tests"), "Covers review 1:\n" + COVERS.replace("review 1:", "review 2:")):
            self.assertEqual(self.one(body=body), ["ann"], body)

    def test_substitute_by_author_side_does_not_count(self):
        self.assertEqual(self.one(side=("author", "bo")), ["ann"])
        self.assertEqual(self.one(side=None), ["ann"])

    def test_substitute_by_login_that_is_not_core_does_not_count(self):
        for who in ("Mia", "stranger"):
            self.assertEqual(self.one(who=who), ["ann"], who)


class Merged(unittest.TestCase):
    """Which merges of the base branch keep a substitute's approval. The trees are read as git's API gives them."""
    WAS = {"a": "1", "b": "1", "d": {"x": "1", "y": "1", "e": {"z": "1"}}}
    OURS = {"a": "2", "b": "1", "d": {"x": "2", "y": "1", "e": {"z": "1"}}, "new": {"n": "1"}}
    THEIRS = {"a": "1", "b": "3", "d": {"x": "1", "y": "3", "e": {"z": "3"}}}
    BOTH = {"a": "2", "b": "3", "d": {"x": "2", "y": "3", "e": {"z": "3"}}, "new": {"n": "1"}}

    def setUp(self):
        self.trees, self.files = {}, lambda was, ours, theirs: {("1", "2", "3"): "23"}.get((was, ours, theirs))

    def tree(self, files):
        found = {n: ("040000", "tree", self.tree(it)) if isinstance(it, dict) else ("100644", "blob", it)
                 for n, it in files.items()}
        name = repr(sorted(found.items()))
        self.trees[name] = found
        return name

    def merged(self, was, ours, theirs, result):
        return H.only_merged(*map(self.tree, (was, ours, theirs, result)), self.trees.__getitem__, self.files)

    def test_a_merge_that_takes_each_file_from_one_side_is_clean(self):
        self.assertTrue(self.merged(self.WAS, self.OURS, self.THEIRS, self.BOTH))
        self.assertTrue(self.merged(self.WAS, self.OURS, self.OURS, self.OURS))
        self.assertTrue(self.merged(self.WAS, {**self.WAS, "f": {"n": "1"}}, {**self.WAS, "f": {"m": "1"}},
                                    {**self.WAS, "f": {"n": "1", "m": "1"}}))

    def test_a_merge_with_a_hand_in_it_is_not_clean(self):
        for change in ({"a": "4"}, {"b": "1"}, {"more": "1"}, {"new": {}}, {"d": {**self.BOTH["d"], "y": "1"}},
                       {"d": {**self.BOTH["d"], "e": {"z": "4"}}}, {"d": "1"}):
            self.assertFalse(self.merged(self.WAS, self.OURS, self.THEIRS, {**self.BOTH, **change}), change)

    def test_a_file_that_both_sides_changed_has_to_be_what_git_makes_of_it(self):
        ours, theirs = {**self.WAS, "a": "2"}, {**self.WAS, "a": "3"}
        self.assertTrue(self.merged(self.WAS, ours, theirs, {**self.WAS, "a": "23"}))
        for result in (ours, theirs, {**self.WAS, "a": "24"}):
            self.assertFalse(self.merged(self.WAS, ours, theirs, result))
        self.assertFalse(self.merged(self.WAS, ours, {**self.WAS, "a": "4"}, {**self.WAS, "a": "24"}))
        gone = {n: it for n, it in self.WAS.items() if n != "d"}
        self.assertFalse(self.merged(self.WAS, gone, self.THEIRS, gone))

    def test_git_merges_the_lines_of_both_sides_and_no_conflict(self):
        was, ours, theirs = (b"".join(b"%d\n" % n for n in it) for it in
                             ((1, 2, 3, 4, 5, 6, 7), (0, 2, 3, 4, 5, 6, 7), (1, 2, 3, 4, 5, 6, 8)))
        both = subprocess.run(["git", "hash-object", "--stdin"], input=b"0\n2\n3\n4\n5\n6\n8\n", check=True,
                              capture_output=True).stdout.decode().strip()
        self.assertEqual(H.file_merge([was, ours, theirs]), both)
        self.assertIsNone(H.file_merge([was, ours, was.replace(b"1", b"9")]))

    def test_too_many_folders_are_not_proved(self):
        def wide(*names):
            return {f"f{i}": {n: "1" for n in names} for i in range(9)}
        for most, proved in ((10, False), (11, True)):
            with unittest.mock.patch.object(H, "TREES", most):
                self.assertEqual(self.merged({}, wide("a"), wide("b"), wide("a", "b")), proved)

    def answers(self, merge, status="ahead", parents=2):
        """GitHub's answers about HEAD, which merged "main" into OLD."""
        trees = {HEAD: merge, OLD: self.OURS, "m" * 40: self.THEIRS, "w" * 40: self.WAS}
        ids = {sha: self.tree(files) for sha, files in trees.items()}

        def answer(path):
            if "/git/trees/" in path:
                return [{"truncated": False, "tree": [{"path": n, "mode": m, "type": t, "sha": s} for n, (m, t, s)
                                                      in self.trees[path.split("/git/trees/")[1]].items()]}]
            if "/git/commits/" in path:
                sha = path.split("/git/commits/")[1]
                above = [OLD, "m" * 40][:parents] if sha == HEAD else ["w" * 40]
                return [{"tree": {"sha": ids[sha]}, "parents": [{"sha": it} for it in above]}]
            return [{"status": status, "merge_base_commit": {"sha": "w" * 40}}]
        return answer

    def test_the_head_before_a_clean_merge_of_the_base_counts_too(self):
        self.assertEqual(H.same_change("o/r", HEAD, "main", self.answers(self.BOTH)), [HEAD, OLD])
        self.assertEqual(H.same_change("o/r", HEAD, "main", self.answers({**self.BOTH, "a": "4"})), [HEAD])
        self.assertEqual(H.same_change("o/r", HEAD, "main", self.answers(self.BOTH, parents=1)), [HEAD])

    def test_a_hand_in_a_folder_that_the_caller_leaves_out_does_not_count(self):
        by_hand = self.answers({**self.BOTH, "a": "4"})
        self.assertEqual(H.same_change("o/r", HEAD, "main", by_hand, ("d",)), [HEAD, OLD])
        in_d = self.answers({**self.BOTH, "d": {**self.BOTH["d"], "y": "1"}})
        self.assertEqual(H.same_change("o/r", HEAD, "main", in_d, ("d",)), [HEAD])
        self.assertEqual(H.same_change("o/r", HEAD, "main", by_hand, ("d", "not-there")), [HEAD, OLD])

    def test_a_commit_of_its_own_counts_only_when_the_caller_says_it_matters_not(self):
        asked = []

        def untouched(parent, commit):
            asked.append((parent, commit))
            return commit == HEAD
        single = self.answers(self.BOTH, parents=1)
        self.assertEqual(H.same_change("o/r", HEAD, "main", single, untouched=untouched), [HEAD, OLD])
        self.assertEqual(asked, [(OLD, HEAD), ("w" * 40, OLD)])

    def test_a_merge_of_another_branch_does_not_count(self):
        for status in ("diverged", "behind"):
            self.assertEqual(H.same_change("o/r", HEAD, "main", self.answers(self.BOTH, status)), [HEAD])

    def test_a_substitutes_approval_outlives_a_clean_merge_of_the_base(self):
        reviews = [review("Ann", "CHANGES_REQUESTED"), review("Bo", "APPROVED", 2, LATER, OLD, COVERS)]
        for merge, holds in ((self.BOTH, 0), ({**self.BOTH, "a": "4"}, 1)):
            about = self.answers(merge)

            def ask(path):
                if "/reviews" in path:
                    return [reviews]
                if "/timeline" in path:
                    return [[again()]]
                if path.endswith("/pulls/7"):
                    return [{"user": {"login": "Author"}, "base": {"sha": "c" * 40, "ref": "main"}}]
                if f"...{HEAD}" in path:
                    return [{"total_commits": 0, "commits": []}]
                return about(path)
            got, _ = H.on_pull_request("o/r", 7, HEAD, Reading.ROLES, ask)
            self.assertEqual(len(got), holds)


class Reading(unittest.TestCase):
    ROLES = "Core maintainers: @Ann @Bo\n\nALL\nM:\t@Mia\nM:\t@org/team\n"

    def ask(self, reviews, events=(), commits=(), total=None, asked=None):
        def answer(path):
            (asked if asked is not None else []).append(path)
            if "/reviews" in path:
                return [reviews[:1], reviews[1:]]
            if "/timeline" in path:
                return [list(events)]
            if "/compare/" in path:
                return [{"total_commits": len(commits) if total is None else total,
                         "commits": [{"author": {"login": c}, "committer": None} for c in commits]}]
            return [{"user": {"login": "Author"}, "base": {"sha": "c" * 40}}]
        return answer

    def test_the_roles_are_the_logins_of_maintainers(self):
        self.assertEqual(H.core_maintainers(self.ROLES), {"ann", "bo"})
        self.assertEqual(H.maintainers(self.ROLES), {"mia"})
        self.assertIn(OWNER, H.maintainers((Path(__file__).resolve().parents[2] / "MAINTAINERS").read_text()))

    def test_the_commits_are_part_of_the_authors_side(self):
        gone = [review("Ann", "DISMISSED")]
        for commits, total, holds in ((["author"], None, 0), (["author", "Bo"], None, 1), (["author"], 2, 1)):
            got, _ = H.on_pull_request("o/r", 7, HEAD, self.ROLES, self.ask(gone, [dismissed()], commits, total))
            self.assertEqual(len(got), holds, (commits, total))

    def test_a_pull_request_without_a_request_costs_one_question(self):
        asked = []
        reviews = [review("Ann", "APPROVED"), review("Bo", "COMMENTED", 2)]
        self.assertEqual(H.on_pull_request("o/r", 7, HEAD, self.ROLES, self.ask(reviews, asked=asked)), ([], []))
        self.assertEqual(len(asked), 1)

    def test_an_answer_github_did_not_give_is_not_free(self):
        def down(path):
            raise subprocess.CalledProcessError(1, "gh")
        with tempfile.NamedTemporaryFile("w", suffix=".txt") as roles, contextlib.redirect_stdout(io.StringIO()) as out:
            roles.write(self.ROLES)
            roles.flush()
            self.assertEqual(H.main(["o/r", "7", HEAD, roles.name], down), 2)
            self.assertEqual(H.main(["o/r", "7", HEAD, roles.name], self.ask([review("Ann", "CHANGES_REQUESTED")])), 1)
            self.assertEqual(H.main(["o/r", "7", HEAD, roles.name], self.ask([])), 0)
        self.assertIn("is not free", out.getvalue())


if __name__ == "__main__":
    unittest.main()
