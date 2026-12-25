#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Which requests for changes still hold a pull request, whoever wrote it and however it is merged.

A review that asks for changes holds the pull request when its reviewer is the owner, a core maintainer or a
maintainer (MAINTAINERS on the base branch, never the pull request's own copy). It ends in one of three ways:

1. The same reviewer approves.
2. The owner or a core maintainer who is not on the author's side dismisses it, and the dismissal says why:

       Sets aside review <review id> by @<login> at <sha7>.
       Point 1: <the point in a few words> - answered at <path>:<line> in <head sha7>.
       Head: <full head sha>

3. The reviewer was asked again, WAIT_DAYS have passed since, and then another core maintainer who is not on the
   author's side approves the exact head with `Covers review <review id>:` and below it one line per point:

       Point 1: <the point in a few words> - answered at <path>:<line>.

   Merging the base branch in keeps that approval, if no hand was in the merge: every changed file is whole from one
   side, or is what `git merge-file` makes of the two. A merge of which that can't be shown ends it.

A comment review, a new commit, the author's word and silence end nothing. A dismissal by someone else, one without
those lines, and one that names an older head are ignored. The author's side is the pull request's author with the
author and committer of each of its commits. The gate cannot know how many points a review makes: it wants them
numbered from 1 without a gap, and the reader sees which are missing.

Read by trusted_base.py (a required check), automerge_bot.py and tools/maintainer/land-pr.sh, which asks
right before it merges, because a check that passed an hour ago knows no newer review.

Usage: review_hold.py REPO PR HEAD_SHA MAINTAINERS_FILE     (exit 0: free, 1: held, 2: GitHub did not answer)
"""
import base64
import datetime as dt
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

OWNER = "noler-projects"
TREES = 400  # folders to read of one merge before it counts as not proved
WAIT_DAYS = 7  # over a weekend or a holiday, and short enough that work does not rot
POINT = re.compile(r"^\s*(?:[-*]\s+)?Point (\d+):\s*(\S.*)$", re.M | re.I)
PLACE = re.compile(r"\s[\w./-]*\w:\d+\b")  # path:line


def core_maintainers(text):
    """The GitHub logins on MAINTAINERS' `Core maintainers:` line, lower-cased."""
    m = re.search(r"^Core maintainers:(.*)$", text, flags=re.M)
    return {w.lstrip("@").lower() for w in m.group(1).split()} if m else set()


def maintainers(text):
    """The GitHub logins on MAINTAINERS' `M:` lines, lower-cased; a team is not a login."""
    return {m.lower() for m in re.findall(r"^M:\s*@([A-Za-z0-9-]+)\s*$", text, flags=re.M)}


def login(user):
    return ((user or {}).get("login") or "").lower()


def when(text):
    return dt.datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=dt.timezone.utc)


def points(text, head=None):
    """True when text answers points 1, 2, ... each with a file and line, and in this head when one is given."""
    found = [(int(n), rest) for n, rest in POINT.findall(text)]
    if not found or [n for n, _ in found] != list(range(1, len(found) + 1)):
        return False
    if not all(PLACE.search(rest) for _, rest in found):
        return False
    return head is None or all((m := re.search(r"\bin ([0-9a-f]{7,40})\b", rest)) and head.startswith(m.group(1))
                               for _, rest in found)


def dismissals(events):
    """Review id -> (who dismissed it, the message, the state it had)."""
    found = {}
    for e in events:
        if e.get("event") == "review_dismissed":
            d = e.get("dismissed_review") or {}
            found[d.get("review_id")] = (login(e.get("actor")), d.get("dismissal_message") or "",
                                         (d.get("state") or "").upper())
    return found


def requests(reviews, events):
    """The newest verdict of each reviewer, where it is or was a request for changes: login -> review."""
    gone, newest = dismissals(events), {}
    for r in sorted(reviews, key=lambda r: (r.get("submitted_at") or "", r["id"])):
        state = r["state"]
        if state == "DISMISSED":  # GitHub no longer says what it was; the event does
            state = gone.get(r["id"], ("", "", ""))[2] or "CHANGES_REQUESTED"
        if state in ("APPROVED", "CHANGES_REQUESTED"):
            newest[login(r.get("user"))] = (state, r)
    return {who: r for who, (state, r) in newest.items() if state == "CHANGES_REQUESTED"}


def set_aside(review, events, may, head):
    """True when someone who may dismissed the review and answered its points at this head."""
    by, said, _ = dismissals(events).get(review["id"], ("", "", ""))
    return (review["state"] == "DISMISSED" and by in may
            and re.search(rf"^\s*Sets aside review {review['id']}\b", said, re.M | re.I) is not None
            and re.search(rf"^\s*Head: {head}\s*$", said, re.M | re.I) is not None and points(said, head))


def covered(review, reviews, events, may, heads):
    """True when another core maintainer's approval of one of these heads stands in for the silent reviewer."""
    who = login(review.get("user"))
    asked = [when(e["created_at"]) for e in events if e.get("event") == "review_requested"
             and login(e.get("requested_reviewer")) == who and e["created_at"] > review["submitted_at"]]
    if not asked:
        return False
    due = min(asked) + dt.timedelta(days=WAIT_DAYS)
    for r in reviews:
        if r["state"] == "APPROVED" and r.get("commit_id") in heads and login(r.get("user")) in may - {who} \
                and when(r["submitted_at"]) >= due:
            part = re.split(rf"^\s*Covers review {review['id']}:", r.get("body") or "", flags=re.M | re.I)
            if len(part) == 2 and points(re.split(r"^\s*Covers review \d+:", part[1], flags=re.M | re.I)[0]):
                return True
    return False


def file_merge(texts):
    """The git id of what git makes of a file's three texts, (base, ours, theirs), or None if they conflict."""
    with tempfile.TemporaryDirectory() as folder:
        base, ours, theirs = (Path(folder, name) for name in ("base", "ours", "theirs"))
        for path, text in zip((base, ours, theirs), texts):
            path.write_bytes(text)
        done = subprocess.run(["git", "merge-file", "-p", "--diff-algorithm=histogram", ours, base, theirs],
                              capture_output=True)
    return hashlib.sha1(b"blob %d\0" % len(done.stdout) + done.stdout).hexdigest() if done.returncode == 0 else None


def only_merged(base, ours, theirs, result, read, merge):
    """True when the folder `result` is what merging the two sides gives with no hand in it.

    Each is the id of a git tree, or None for a folder that is not there. read: the id -> {name: (mode, type, id)}.
    merge: the ids of a file's three texts -> the id of the merged one, or None.
    """
    waiting = [(base, ours, theirs, result)]
    for _ in range(TREES):
        if not waiting:
            return True
        folders = [read(it) if it else {} for it in waiting.pop()]
        for name in sorted(set().union(*folders)):
            was, our, their, now = (folder.get(name) for folder in folders)
            if our in (was, their) or their == was:
                if now != (their if our in (was, their) else our):
                    return False
            elif now and all(it is None or it[1] == "tree" for it in (was, our, their, now)):
                waiting.append(tuple(it and it[2] for it in (was, our, their, now)))
            elif not (was and our and their and now and {it[:2] for it in (was, our, their, now)} == {now[:2]}
                      and now[1] == "blob" and now[0] != "120000" and merge(was[2], our[2], their[2]) == now[2]):
                return False
    return False


def same_change(repo, head, branch, ask, folders=None, untouched=None):
    """This head, and each earlier one of the pull request that since then only had the base branch merged in.

    folders: names in the root folder, when what a merge did to the others does not matter to the caller.
    untouched: (parent, commit) -> whether what a commit of its own changed does not matter to the caller either.
    """
    def read(tree):
        found = ask(f"repos/{repo}/git/trees/{tree}")[0]
        if found["truncated"]:
            raise ValueError(f"GitHub cut the folder {tree} short")
        return {e["path"]: (e["mode"], e["type"], e["sha"]) for e in found["tree"]}

    def merge(*ids):
        return file_merge([base64.b64decode(ask(f"repos/{repo}/git/blobs/{it}")[0]["content"]) for it in ids])

    def commit(sha):
        found = ask(f"repos/{repo}/git/commits/{sha}")[0]
        return found["tree"]["sha"], [p["sha"] for p in found["parents"]]

    heads = [head]
    while len(heads) < 20:
        result, parents = commit(heads[-1])
        if len(parents) == 1 and untouched and untouched(parents[0], heads[-1]):
            heads.append(parents[0])
            continue
        if len(parents) != 2:
            break
        ours, merged = parents
        if ask(f"repos/{repo}/compare/{merged}...{branch}?per_page=1")[0]["status"] not in ("ahead", "identical"):
            break  # it isn't of the base branch
        base = ask(f"repos/{repo}/compare/{ours}...{merged}?per_page=1")[0]["merge_base_commit"]["sha"]
        roots = [*(commit(it)[0] for it in (base, ours, merged)), result]
        if folders:
            sides = [[(read(root).get(folder) or (None,) * 3)[2] for root in roots] for folder in folders]
        else:
            sides = [roots]
        if not all(only_merged(*side, read, merge) for side in sides):
            break
        heads.append(ours)
    return heads


def standing(reviews, events, core, others, owner, author_side, head, heads=None):
    """[(login, review id, message)] for each request for changes that still holds; [] means free.

    core, others and owner: who has a role, lower-cased. author_side: logins, lower-cased, or None when GitHub
    did not list every commit; then nobody but the reviewer can end a request. heads: what same_change says.
    """
    unbiased = (lambda logins: set() if author_side is None else logins - author_side)
    held = []
    for who, r in sorted(requests(reviews, events).items()):
        if who not in core | others | {owner} or set_aside(r, events, unbiased(core | {owner}), head) \
                or covered(r, reviews, events, unbiased(core), heads or [head]):
            continue
        held.append((who, r["id"], f"held: @{r['user']['login']} asked for changes (review {r['id']} at "
                     f"{(r.get('commit_id') or '?')[:7]}). It ends when they approve, or {WAIT_DAYS} days after a "
                     f"re-request another core maintainer approves {head[:7]} with \"Covers review {r['id']}:\" "
                     "and each point."))
    return held


def without_role(reviews, events, core, others, owner):
    """One line for each request for changes by someone who has no role, so it is seen and not lost."""
    return [f"request from @{who or 'a deleted account'} does not hold (review {r['id']}): they have no role in "
            "MAINTAINERS. The label `hold` is how a maintainer takes up their objection."
            for who, r in sorted(requests(reviews, events).items()) if who not in core | others | {owner}]


def pages(path):
    """Every page of a GitHub API answer. One that asks for one row a page wants only what each page has: the first."""
    if path.endswith("?per_page=1"):
        return [json.loads(subprocess.run(["gh", "api", path], check=True, capture_output=True, text=True).stdout)]
    return json.loads(subprocess.run(["gh", "api", "--paginate", "--slurp", path], check=True,
                                     capture_output=True, text=True).stdout)


def on_pull_request(repo, number, head, roles, ask=pages):
    """(what holds the pull request at this head, notes). roles: the text of the base's MAINTAINERS."""
    core, others = core_maintainers(roles), maintainers(roles)
    pull = f"repos/{repo}/pulls/{number}"
    reviews = [r for page in ask(f"{pull}/reviews?per_page=100") for r in page]
    if all(r["state"] in ("APPROVED", "COMMENTED", "PENDING") for r in reviews):
        return [], []
    events = [e for page in ask(f"repos/{repo}/issues/{number}/timeline?per_page=100") for e in page]
    pr = ask(pull)[0]
    found = ask(f"repos/{repo}/compare/{pr['base']['sha']}...{head}?per_page=100")
    commits = [c for page in found for c in page["commits"]]
    side = {login(pr["user"])} | {login(c.get(part)) for c in commits for part in ("author", "committer")}
    if len(commits) != found[0]["total_commits"]:
        side = None
    heads = [head]
    if any(r["state"] == "APPROVED" and r.get("commit_id") != head and "covers review" in (r.get("body") or "").lower()
           for r in reviews):
        heads = same_change(repo, head, pr["base"]["ref"], ask)
    return (standing(reviews, events, core, others, OWNER, side, head, heads),
            without_role(reviews, events, core, others, OWNER))


def main(argv, ask=pages):
    if len(argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    repo, number, head, roles = argv
    try:
        held, notes = on_pull_request(repo, number, head, Path(roles).read_text(encoding="utf-8"), ask)
    except (subprocess.CalledProcessError, ValueError, KeyError, IndexError, TypeError) as e:
        print(f"review-hold: the reviews of #{number} could not be read, so it is not free: {e!r}")
        return 2
    for line in notes + [why for _, _, why in held]:
        print(line)
    return 1 if held else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
