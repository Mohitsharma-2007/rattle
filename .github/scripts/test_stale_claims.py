"""stale_claims.py: whose claim is kept, reminded and released, and what is sent to GitHub."""
import datetime
import pathlib
import unittest

import stale_claims as claims

REPO = "openrattleorg/rattle"
NOW = datetime.datetime(2026, 12, 24, 7, 30, tzinfo=datetime.timezone.utc)
WORKFLOW = pathlib.Path(__file__).resolve().parents[1] / "workflows" / "release-stale-claims.yml"


def ago(**time):
    return (NOW - datetime.timedelta(**time)).strftime("%Y-%m-%dT%H:%M:%SZ")


def taken(who="ada", **time):
    return {"event": "assigned", "actor": {"login": claims.BOT}, "assignee": {"login": who}, "created_at": ago(**time)}


def said(who="ada", body="on it", **time):
    return {"event": "commented", "actor": {"login": who}, "user": {"login": who}, "body": body, "created_at": ago(**time)}


def reminder(who="ada", **time):
    return said(claims.BOT, claims.REMINDER % who + claims.MARK % who, **time)


def pull(who="ada", state="open", repo=REPO, closed=None, **time):
    return {"event": "cross-referenced", "actor": {"login": who}, "created_at": ago(**time),
            "source": {"issue": {"pull_request": {"url": "u"}, "user": {"login": who}, "state": state, "closed_at": closed,
                                 "repository": {"full_name": repo}}}}


class Verdict(unittest.TestCase):
    def verdict(self, *timeline, who="ada"):
        return claims.verdict(who, timeline, REPO, NOW)

    def test_a_fresh_claim_is_kept(self):
        self.assertEqual(self.verdict(taken(days=1, hours=23)), "keep")

    def test_two_quiet_days_bring_one_reminder(self):
        self.assertEqual(self.verdict(taken(days=2)), "remind")
        self.assertEqual(self.verdict(taken(days=2, hours=5), reminder(hours=5)), "keep")

    def test_three_quiet_days_and_a_reminder_release(self):
        self.assertEqual(self.verdict(taken(days=3), reminder(days=1)), "release")

    def test_an_old_claim_is_reminded_first_and_has_a_day_to_answer(self):
        self.assertEqual(self.verdict(taken(days=30)), "remind")
        self.assertEqual(self.verdict(taken(days=30), reminder(hours=19)), "keep")
        self.assertEqual(self.verdict(taken(days=30), reminder(hours=20)), "release")

    def test_an_answer_starts_the_days_again(self):
        self.assertEqual(self.verdict(taken(days=9), reminder(days=2), said(days=1)), "keep")

    def test_a_reminder_before_the_last_answer_does_not_count(self):
        self.assertEqual(self.verdict(taken(days=9), reminder(days=6), said(days=4)), "remind")

    def test_being_mentioned_is_no_sign_of_work(self):
        mentioned = [{"event": kind, "actor": {"login": "ada"}, "created_at": ago(hours=20)}
                     for kind in ("mentioned", "subscribed")]
        self.assertEqual(self.verdict(taken(days=9), reminder(hours=20), *mentioned), "release")

    def test_what_others_do_does_not_keep_a_claim(self):
        others = [taken("bob", hours=1), said("bob", hours=1), pull("bob", hours=1),
                  said(None, hours=1), reminder("bob", days=8)]
        others[3]["user"] = None  # a deleted account
        self.assertEqual(self.verdict(taken(days=9), *others), "remind")

    def test_an_open_pull_request_keeps_the_claim(self):
        self.assertEqual(self.verdict(taken(days=40), reminder(days=39), pull(days=38)), "keep")

    def test_a_pull_request_in_another_repository_only_counts_as_a_sign(self):
        self.assertEqual(self.verdict(taken(days=40), reminder(days=30), pull(repo="ada/rattle", days=38)), "release")

    def test_the_days_count_from_when_the_pull_request_closed(self):
        self.assertEqual(self.verdict(taken(days=40), pull(state="closed", closed=ago(days=1), days=38)), "keep")
        self.assertEqual(self.verdict(taken(days=40), pull(state="closed", closed=ago(days=4), days=38)), "remind")

    def test_a_commit_that_names_the_issue_is_a_sign(self):
        commit = {"event": "referenced", "actor": {"login": "ada"}, "created_at": ago(days=1)}
        self.assertEqual(self.verdict(taken(days=9), commit), "keep")

    def test_a_holder_without_any_event_is_reminded(self):
        self.assertEqual(self.verdict(), "remind")


class Settle(unittest.TestCase):
    def settle(self, timeline, *holders, dry=False):
        sent = []
        issue = {"number": 7, "assignees": [{"login": who} for who in holders]}
        lines = claims.settle(issue, REPO, NOW, lambda *args, **fields: sent.append((args[1:], fields)),
                              lambda path: timeline, dry)
        return sent, lines

    def test_each_holder_is_judged_alone(self):
        sent, lines = self.settle([taken(days=9), reminder(days=1), taken("bob", hours=3)], "ada", "bob")
        self.assertEqual(lines, ["#7 ada: release"])
        self.assertEqual(sent, [
            (("DELETE", "repos/%s/issues/7/assignees" % REPO), {"assignees": ["ada"]}),
            (("POST", "repos/%s/issues/7/comments" % REPO), {"body": claims.RELEASED % "ada"})])

    def test_the_label_goes_with_the_last_holder(self):
        timeline = [taken(days=9), taken("bob", days=9), reminder(days=1), reminder("bob", days=1)]
        sent, _ = self.settle(timeline, "ada", "bob")
        self.assertEqual([args for args, _ in sent if "labels" in args[1]],
                         [("DELETE", "repos/%s/issues/7/labels/claimed" % REPO)])
        self.assertEqual(sent[-2][0][1].rsplit("/", 1)[1], "claimed")

    def test_the_reminder_that_is_sent_is_found_again(self):
        sent, _ = self.settle([taken(days=2)], "ada")
        ((_, fields),) = sent
        self.assertIsNotNone(claims.reminded("ada", [said(claims.BOT, fields["body"], hours=1)]))
        self.assertIsNone(claims.reminded("ada", [said("bob", fields["body"], hours=1)]))

    def test_a_dry_run_sends_nothing(self):
        sent, lines = self.settle([taken(days=2)], "ada", dry=True)
        self.assertEqual((sent, lines), ([], ["#7 ada: remind"]))


class Wired(unittest.TestCase):
    def test_the_workflow_runs_it_every_day(self):
        text = WORKFLOW.read_text()
        self.assertIn("python3 -B .github/scripts/stale_claims.py\n", text)
        self.assertRegex(text, r'cron: "\d+ \d+ \* \* \*"')

    def test_the_words_name_the_days_that_count(self):
        self.assertEqual((claims.REMIND.days, claims.LAPSE.days), (2, 3))
        self.assertIn("quiet here for two days", claims.REMINDER)
        self.assertIn("quiet for three days", claims.RELEASED)


if __name__ == "__main__":
    unittest.main()
