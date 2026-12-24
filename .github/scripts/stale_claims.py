#!/usr/bin/env python3
"""Free the claims on issues that have gone quiet, so somebody else can take them.

    GH_REPO=owner/name GH_TOKEN=... python3 -B .github/scripts/stale_claims.py [--dry-run]

A claim is an assignee of an open issue labelled `claimed` (claim.yml sets both).
It is kept by what its holder does: taking it, a comment on the issue, a commit or
a pull request that names the issue. An open pull request of theirs that names the
issue keeps it for as long as it is open, because then the waiting may be ours.

After REMIND quiet days the holder gets one friendly reminder. After LAPSE quiet
days, and never less than NOTICE after that reminder, the claim is released. Each
holder of an issue is judged alone. release-stale-claims.yml runs this once a day.
"""
import datetime
import json
import os
import subprocess
import sys

REMIND = datetime.timedelta(days=2)
LAPSE = datetime.timedelta(days=3)
# A daily run starts some minutes earlier or later than the one before it.
NOTICE = datetime.timedelta(hours=20)
BOT = "github-actions[bot]"
MARK = "<!-- claim-reminder: %s -->"

REMINDER = """@%s, thank you for taking this one! It has been quiet here for two days, so this is a friendly check-in.

If you are still on it, a short comment here keeps it yours, and so does opening a draft pull request that names this issue. Questions are welcome too; we are glad to help. If we hear nothing by tomorrow, the claim is released so that somebody else can try. You can always take it again with `/claim`.
"""
RELEASED = """@%s, thank you for your interest in this issue! It has been quiet for three days, so it is open to everybody again. You are very welcome to take it back at any time: comment `/claim`.
"""


def when(text):
    return datetime.datetime.fromisoformat(text.replace("Z", "+00:00"))


def login(user):
    """The name of a user as GitHub gives it; a deleted account is null."""
    return (user or {}).get("login")


def last_sign(who, timeline, repo):
    """When who last did something for the issue, or None while their pull request is open.

    GitHub also lists `mentioned` and `subscribed` under the name of whoever a
    comment mentions. Those are not their doing: our own reminder makes both.
    """
    signs = []
    for event in timeline:
        kind = event.get("event")
        if kind == "assigned":
            if login(event.get("assignee")) == who:
                signs.append(event["created_at"])
        elif kind == "commented":
            if login(event.get("user")) == who:
                signs.append(event["created_at"])
        elif kind in ("referenced", "cross-referenced"):
            if login(event.get("actor")) == who:
                signs.append(event["created_at"])
            source = (event.get("source") or {}).get("issue") or {}
            if (source.get("pull_request") and login(source.get("user")) == who
                    and (source.get("repository") or {}).get("full_name") == repo):
                if source["state"] == "open":
                    return None
                signs.append(source["closed_at"])
    # Someone assigned before GitHub kept the event has no sign at all.
    return max(map(when, signs), default=datetime.datetime.min.replace(tzinfo=datetime.timezone.utc))


def reminded(who, timeline):
    """When the last reminder to who was written, or None."""
    return max((when(event["created_at"]) for event in timeline
                if event.get("event") == "commented" and login(event.get("user")) == BOT
                and MARK % who in (event.get("body") or "")), default=None)


def verdict(who, timeline, repo, now):
    """"keep", "remind" or "release" for who's claim."""
    last = last_sign(who, timeline, repo)
    if last is None or now - last < REMIND:
        return "keep"
    notice = reminded(who, timeline)
    if notice is None or notice < last:
        return "remind"
    if now - last >= LAPSE and now - notice >= NOTICE:
        return "release"
    return "keep"


def gh(*args, **fields):
    """One call of GitHub's API; fields go in as JSON, never through a shell."""
    if fields:
        args += ("--input", "-")
    done = subprocess.run(["gh", "api", *args], input=json.dumps(fields) if fields else None,
                          capture_output=True, text=True, timeout=120)
    if done.returncode:
        raise RuntimeError("gh api %s: %s" % (" ".join(args), done.stderr.strip()))
    return done.stdout


def pages(path):
    """Every item of a list, over all its pages."""
    return [json.loads(line) for line in gh("--paginate", path, "--jq", ".[] | tojson").splitlines()]


def settle(issue, repo, now, call=gh, read=pages, dry=False):
    """Judge each claim on issue, act on it, and return a line for each act."""
    at = "repos/%s/issues/%d" % (repo, issue["number"])
    timeline = read(at + "/timeline?per_page=100")
    holders = [login(user) for user in issue["assignees"]]
    left, lines = len(holders), []
    for who in holders:
        what = verdict(who, timeline, repo, now)
        if what == "keep":
            continue
        lines.append("#%d %s: %s" % (issue["number"], who, what))
        if what == "release":
            left -= 1
        if dry:
            continue
        if what == "remind":
            call("-X", "POST", at + "/comments", body=REMINDER % who + "\n" + MARK % who)
        else:
            call("-X", "DELETE", at + "/assignees", assignees=[who])
            if not left:
                call("-X", "DELETE", at + "/labels/claimed")
            call("-X", "POST", at + "/comments", body=RELEASED % who)
    return lines


def main():
    repo = os.environ["GH_REPO"]
    now = datetime.datetime.now(datetime.timezone.utc)
    failed = 0
    for issue in pages("repos/%s/issues?labels=claimed&state=open&per_page=100" % repo):
        if issue.get("pull_request"):
            continue
        try:
            for line in settle(issue, repo, now, dry="--dry-run" in sys.argv[1:]):
                print(line)
        except RuntimeError as error:  # one issue that GitHub refuses does not hold up the others
            print("#%d: %s" % (issue["number"], error), file=sys.stderr)
            failed = 1
    return failed


if __name__ == "__main__":
    sys.exit(main())
