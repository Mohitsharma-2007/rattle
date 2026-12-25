#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""A pull request shows that its author ran tools/check.py before CI spends a runner on it.

The queue is shared by everyone: a pull request that a local run would have
failed used to take hours of runners first. So tools/check.py ends with a
line for the pull request's description, and it names the commit it passed on:

    - [x] My checks are green: `tools/check.py` passed at `0123456789ab`

or, when its author left to CI what CI runs anyway, one that says so:

    - [x] My checks are green: `tools/check.py --before-ci` passed at `0123456789ab` (CI runs the tests)

Until the description has that ticked line, naming a commit of this pull
request, no long job starts (antt.yml's `changes`, and the first job of each
other long workflow) and trusted-base fails, so nothing can merge. Adding the
line is enough: the sweep starts the tests again in their turn (ci_slots.py pump),
and automerge_bot.py the other held runs. The landing gate has no box of its
own: it starts only after the tests passed.

An agent that writes or sends the pull request answers for it too, in a ticked
line of its own under "LLM use" that names it (the owner, 23 Dec 2026):

    - [x] Agent: Claude Code (claude-opus-5-5) declares that the checks passed on what it submits.

Only a pull request that ticks "No LLM was used" goes without it. When a check
fails, the agent helps the person it works for to get it green, then submits.

A later commit does not need a new line: the quick checks (`repo` in antt.yml)
run on every push and still go first. The line is the author's word, not
proof; what it stops is a pull request nobody ran anything on.

A pull request that changes a protected file (the trusted base, or a path that
is the owner's alone; CODEOWNERS says which) also waits for a person: nothing
long starts until the owner or a core maintainer (MAINTAINERS) comments `/ci`
on it or approves it. Their own pull requests start at once.

Usage: GH_REPO=OWNER/NAME pr_box.py [--line] NUMBER    (needs gh and GH_TOKEN)
       --line judges the description alone, for trusted-base, which starts nothing
"""
import json
import os
import re
import subprocess
import sys

import trusted_base
from model_declaration import FULL_SINCE, declaration_problem

COMMAND = "tools/check.py"
# Pull requests opened before the box existed never saw it.
SINCE = "2026-12-22T21:00:00Z"
# The same for the agent's own line.
AGENT_SINCE = "2026-12-23T12:00:00Z"
# One question to GitHub lists at most this many commits or files of a pull request.
LISTED = 100
OWNER = "noler-projects"
START = re.compile(r"^\s*/ci\s*$", re.M)
QUESTION = """query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    body createdAt author { __typename login }
    commits(last: 100) { nodes { commit { oid } } }
    files(first: 100) { nodes { path } }
    comments(last: 100) { nodes { body author { login } } }
    reviews(last: 100, states: APPROVED) { nodes { author { login } } } } } }"""
BEFORE_CI = "--before-ci"
# Any other option of the command runs only a part, or nothing. The command ends at its
# backtick: what the author adds after it may name options of other commands.
LINE = re.compile(r"^\s*[-*+]\s+\[[xX]\]\s(?![^\n]*\b(?:red|not|failed|fails)\b)[^\n]*" + re.escape(COMMAND)
                  + rf"(?![^\n`]*\s--(?!{BEFORE_CI[2:]}\b)[a-z])" + r"[^\n]*?\bpassed at `?([0-9a-f]{12,40})\b", re.M)

# The box in any state: not ticked, ticked with no commit, or answered with a failure.
ANSWER = re.compile(r"^\s*[-*+]\s+\[[ xX]\]\s[^\n]*" + re.escape(COMMAND), re.M)

# The author's licence box (the owner, 26 Dec 2026), asked of pull requests opened from FULL_SINCE on.
APACHE = re.compile(r"^\s*[-*+]\s+\[[xX]\]\s+I may send this under Apache 2\.0\b", re.M)
DECLARES = "declares that the checks passed on what it submits"
AGENT = re.compile(r"^\s*[-*+]\s+\[[xX]\]\s+Agent:[ \t]*([^\n]*?)\s+" + DECLARES + r"\.?\s*$", re.M)
NO_LLM = re.compile(r"^\s*[-*+]\s+\[[xX]\]\s+No LLM was used\b", re.M)
LLM = re.compile(r"^\s*[-*+]\s+\[[xX]\]\s+An LLM helped\b", re.M)
# Said to an agent whose checks are not green: by this gate and by tools/check.py.
HELP = ("If you are an agent: help the person you work for, who may not know how to run the checks. "
        f"Run `python3 {COMMAND}` for them, say in plain words what failed and why, fix it or guide them "
        "one step at a time through what only they can do, and run it again until it passes. Then submit again. "
        "Never tick a box for a check that did not pass, and never weaken a check to make it pass.")


def agent_line(name="HARNESS (MODEL)"):
    """The line the agent that sends the pull request ticks for itself."""
    return f"- [x] Agent: {name} {DECLARES}."


def agent_problem(body, full=False):
    """Why the agent's own declaration is missing or wrong, or None."""
    text = shown(body)
    if NO_LLM.search(text) and not LLM.search(text):
        return None
    names = AGENT.findall(text)
    if not names:
        return ("The agent that wrote or sent this pull request has not declared that the checks passed. It ticks this "
                f"line itself, with its own name, under LLM use: {agent_line('Claude Code (claude-opus-5-5)')} "
                "If no LLM was used, tick `No LLM was used` instead.")
    for name in names:
        wrong = declaration_problem(name, full)
        if wrong:
            return f"The agent's line must name the agent: {wrong}."
    return None


def receipt(commit, before_ci=False, main=None):
    """The line tools/check.py prints for the pull request's description; it names what was run.

    main is the commit of main that was merged with commit for the run, if it was.
    """
    command = f"{COMMAND} {BEFORE_CI}" if before_ci else COMMAND
    notes = [f"merged with main at `{main}`"] if main else []
    notes += ["CI runs the tests"] if before_ci else []
    return f"- [x] My checks are green: `{command}` passed at `{commit}`" + (f" ({'; '.join(notes)})" if notes else "")


def named(body):
    """The commits that ticked lines name."""
    return LINE.findall(shown(body))


def shown(body):
    """The description outside comments and code blocks."""
    text = re.sub(r"<!--.*?(-->|\Z)", "", (body or "").replace("\r\n", "\n"), flags=re.S)
    return re.sub(r"^ {0,3}(```|~~~).*?(^ {0,3}\1|\Z)", "", text, flags=re.S | re.M)


def applies(pr):
    """Not to a bot's pull request, nor to one opened before the box existed."""
    return (pr.get("user") or {}).get("type") != "Bot" and pr["created_at"] >= SINCE


def protected(files):
    """The files a maintainer must look at before CI spends a runner on them."""
    pats = trusted_base.patterns()
    alone = set(trusted_base.owner_only(files))
    return [f for f in files if f in alone or trusted_base.trusted(f, pats)]


def waits(pr):
    """Why a pull request that changes protected files must wait for a person, or None."""
    if not applies(pr):
        return None
    may = trusted_base.core_maintainers() | {OWNER}
    if {who.lower() for who in [pr["user"]["login"], *pr["started_by"]]} & may:
        return None
    found = protected(pr["files"])
    if not found and len(pr["files"]) < LISTED:
        return None
    what = ", ".join(f"`{f}`" for f in found[:3]) + (" and more" if len(found) > 3 else "")
    return (f"This pull request changes protected files ({what or 'too many files to list'}), so CI waits for a person. "
            "It starts within about ten minutes after the owner or a core maintainer comments `/ci` "
            "or approves the pull request. You have nothing to do.")


def problem(pr):
    """Why the pull request's description sends it back, or None."""
    if not applies(pr):
        return None
    how = (f"Run `python3 {COMMAND}` on your last commit, fix what it reports, and put the line it prints "
           f"under Checklist in the description, like: {receipt('0123456789ab')} "
           "CI then starts by itself within about ten minutes; no new push is needed.\n\n" + HELP)
    shas, commits = named(pr.get("body")), pr["commits"]
    if not shas:
        if ANSWER.search(shown(pr.get("body"))):
            return ("The description does not say that your checks are green (the box is not ticked, names no commit "
                    f"or only a part of the checks, or says they failed). Please check yourself and make sure they are green first. {how}")
        return f"The description does not show that you ran the checks. {how}"
    if len(commits) < LISTED and not any(c.startswith(s) for s in shas for c in commits):
        return f"The commit in the {COMMAND} line ({shas[0]}) is not in this pull request. {how}"
    why = agent_problem(pr.get("body"), pr["created_at"] >= FULL_SINCE) if pr["created_at"] >= AGENT_SINCE else None
    if why:
        return f"{why}\n\n{HELP}"
    if pr["created_at"] >= FULL_SINCE and not APACHE.search(shown(pr.get("body"))):
        return ("Tick the licence box under Checklist in the description: "
                "`- [x] I may send this under Apache 2.0`. Only the person who sends the work can say that; "
                "an agent asks its owner before it ticks.")
    return None


def read(repo, number, run=subprocess.run):
    """The pull request as GitHub has it now, in one question (the token's hourly limit is shared)."""
    owner, name = repo.split("/")
    out = run(["gh", "api", "graphql", "-f", f"query={QUESTION}", "-f", f"owner={owner}", "-f", f"name={name}",
               "-F", f"number={number}"], check=True, capture_output=True, text=True).stdout
    pr = json.loads(out)["data"]["repository"]["pullRequest"]

    def login(said):
        return (said["author"] or {}).get("login", "")  # a deleted account has no author
    comments = [c for c in pr["comments"]["nodes"] if START.search(c["body"])]
    return {"body": pr["body"], "created_at": pr["createdAt"],
            "user": {"type": (pr["author"] or {}).get("__typename"), "login": login(pr)},
            "commits": [c["commit"]["oid"] for c in pr["commits"]["nodes"]],
            "files": [f["path"] for f in (pr["files"] or {"nodes": []})["nodes"]],
            "started_by": [login(said) for said in comments + pr["reviews"]["nodes"]]}


def main(argv):
    line_only = argv[:1] == ["--line"]
    argv = argv[line_only:]
    if len(argv) != 1 or not argv[0].isdigit():
        print(__doc__, file=sys.stderr)
        return 2
    pr = read(os.environ["GH_REPO"], argv[0])
    why = problem(pr)
    if why:
        text = why.replace("\n", "%0A")  # a workflow command is one line
        print(f"::error title=Run the checks first::{text}")
        return 1
    why = None if line_only else waits(pr)
    if why:
        print(f"::error title=Waiting for a maintainer::{why}")
        return 1
    print(f"pr-box: {COMMAND} was run, or the box does not apply")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
