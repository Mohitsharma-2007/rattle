#!/usr/bin/env python3
"""Share the free runners fairly: no pusher's runs, our own included, may keep
other people's pull requests and the merge bot waiting.

GitHub starts jobs in the order they were asked for and has no priority, so
a short job (the merge bot, the sweep, trusted-base, ci-ok) starts soon only
while the line is short. This script keeps it short. .github/ci-budget.yaml
holds every number and lists every workflow with the way it takes machines.

  admit    the first step of a pull request's test run (antt.yml), run from
           the base branch's copy of this file. It lets the run go on when a
           slot is free for its pusher, and fails it otherwise: a failed
           first step starts no other job, so the run gives its machine back
           within seconds and waits without one. A run the pump started is
           always let in: the pump did the counting.
  pump     run from main by ci-sweep.yml. It starts the waiting runs again in
           a fair order (people who are not maintainers first, then whoever
           has the fewest runs going, then the longest wait), starts the long
           landing gate only for a pull request whose ci-ok passed, starts
           trusted-base again when the runs of the other workflows have ended
           and it has to say something else now (red_runs.py), starts a
           run on main when its newest commit has no verdict, and cancels a
           pusher's runs beyond their share when a pull request took the
           admit step out of its own copy of the workflow (one that holds a
           machine only when a contributor waits for one).
  watch    the alarm: keeps one issue open while nothing has merged for
           stall_hours though pull requests have been green that long.
  report   who and what used the machines in the last day, as one issue, and
           alarms for a workflow that always fails and for a required job
           that comes close to its time limit.
  check    static, in the repo checks: every workflow is listed in the budget
           and keeps to its kind, so a new workflow or job that takes
           machines without a budget fails here.

It reads runs and pull requests as API data and never checks out or runs a
file from a pull request. Environment: GH_TOKEN, GH_REPO, DRY_RUN (`true`
to only report), GITHUB_STEP_SUMMARY (optional); admit also reads
GITHUB_EVENT_NAME, GITHUB_EVENT_PATH, GITHUB_RUN_ID, GITHUB_TRIGGERING_ACTOR.
"""
from __future__ import annotations

import collections
import datetime as dt
import functools
import json
import os
import re
import subprocess
import sys
from pathlib import Path

import red_runs
from red_runs import REQUIRED, had_a_machine

HERE = Path(__file__).resolve()
BUDGET = HERE.parents[1] / "ci-budget.yaml"
WORKFLOWS = HERE.parents[1] / "workflows"

BOT = "github-actions[bot]"
TESTS = "antt.yml"
LANE = "landing.yml"
# The step of antt.yml that runs `admit`. The pump tells a run that waits
# for a slot from one whose tests failed by this name.
ADMIT_STEP = "A CI slot is free for this pusher (ci_slots.py)"
BOX_STEP = "Its author ran tools/check.py (the line in the description)"  # automerge_bot.py names it too
ADMIT_CALL = "ci_slots.py\" admit"
# What a long job says so that a push starts it on no machine and only the
# pump (a run started again by GITHUB_TOKEN) really runs it.
LANE_IF = "github.event_name != 'pull_request' || github.triggering_actor == 'github-actions[bot]'"
ACTIVE = ("queued", "in_progress", "pending", "requested", "waiting")
# GitHub's words for people with write access: they wait behind the others.
CORE = ("OWNER", "MEMBER", "COLLABORATOR")
KINDS = ("tests", "long", "gated", "own-file", "paths", "light", "no-pr")
STALL_TITLE = "Merging has stalled"
REPORT_TITLE = "CI usage report"
BROKEN_TITLE = "A workflow fails every time it runs"
CLOSE_TITLE = "A required job runs close to its time limit"


# ---------- the budget ----------

def load_budget(text: str) -> tuple[dict[str, int], dict[str, str]]:
    """(the numbers, workflow file -> kind) from ci-budget.yaml."""
    limits, kinds, inside = {}, {}, False
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.split("#", 1)[0].rstrip()
        if not line.strip():
            continue
        if line == "workflows:":
            inside = True
        elif inside and (m := re.fullmatch(r"  ([A-Za-z0-9_.-]+\.ya?ml): ([a-z-]+)", line)):
            kinds[m[1]] = m[2]
        elif not inside and (m := re.fullmatch(r"([a-z_]+): (\d+)", line)):
            limits[m[1]] = int(m[2])
        else:
            raise ValueError(f"ci-budget.yaml line {n}: not `key: number` or `  file.yml: kind`")
    need = {"slots", "pr_runs", "contributor_runs", "author_runs", "matrix_parallel", "long_jobs",
            "long_jobs_idle", "long_minutes", "light_minutes", "max_attempts", "max_waits", "max_starts",
            "max_job_reads", "enforce_after_minutes", "stall_hours", "report_job_reads", "broken_after_failures",
            "near_limit_percent"}
    if need - limits.keys():
        raise ValueError(f"ci-budget.yaml lacks {sorted(need - limits.keys())}")
    return limits, kinds


def when(stamp: str) -> dt.datetime:
    return dt.datetime.fromisoformat(stamp.replace("Z", "+00:00"))


def pusher(run: dict) -> str:
    return (run.get("actor") or {}).get("login") or "?"


def starter(run: dict) -> str:
    return (run.get("triggering_actor") or {}).get("login") or pusher(run)


def is_active(run: dict) -> bool:
    return run.get("status") in ACTIVE


# ---------- admit: is a slot free for this pusher? ----------

def admit(run_id: int, who: str, core: bool, runs: list[dict], limits: dict) -> tuple[bool, str]:
    """(let in, why). runs: the newest pull request runs of the test workflow.

    Only the runs ahead of this one count: those with a lower number and
    those the pump started. So of two pushes at the same moment the earlier
    one is let in, whichever reads the list first.
    """
    ahead = [r for r in runs if r["id"] != run_id and is_active(r)
             and (r["id"] < run_id or starter(r) == BOT)]
    own = sum(1 for r in ahead if pusher(r) == who)
    room = limits["pr_runs"] - (limits["contributor_runs"] if core else 0)
    if own >= limits["author_runs"]:
        return False, (f"{who} has {own} test run(s) waiting or running, and one pusher starts "
                       f"at most {limits['author_runs']} at once")
    if len(ahead) >= room:
        kept = f" ({limits['contributor_runs']} more kept for people who are not maintainers)" if core else ""
        return False, f"{len(ahead)} test run(s) are waiting or running, and {room} may at once{kept}"
    return True, f"{len(ahead)} of {room} slot(s) taken, {own} by {who}"


DEFERRED = """This run waits for a free CI slot: {why}.

Nothing is wrong with the pull request, and there is nothing to do. The run
starts again by itself, people who are not maintainers first, then whoever has
the fewest runs going. Pushing again does not move it forward: a new push
goes to the back of the line. (.github/ci-budget.yaml holds the numbers.)"""


def admit_main(env=os.environ, api=None) -> int:
    api = api or gh
    if env.get("GITHUB_EVENT_NAME") != "pull_request":
        return 0
    if env.get("GITHUB_TRIGGERING_ACTOR") == BOT:
        print("started by the pump, which counted the slots")
        return 0
    try:
        limits, _ = load_budget(BUDGET.read_text(encoding="utf-8"))
        event = json.loads(Path(env["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
        runs = api(f"repos/{env['GH_REPO']}/actions/workflows/{TESTS}/runs?event=pull_request&per_page=100")
        core = (event.get("pull_request") or {}).get("author_association") in CORE
        ok, why = admit(int(env["GITHUB_RUN_ID"]), env.get("GITHUB_ACTOR", "?"), core,
                        runs["workflow_runs"], limits)
        if not ok:
            jobs_of = jobs_reader(api, env["GH_REPO"])
            ok, why = admit(int(env["GITHUB_RUN_ID"]), env.get("GITHUB_ACTOR", "?"), core,
                            in_the_way(runs["workflow_runs"], jobs_of), limits)
    except Exception as e:  # noqa: BLE001  a slot check that cannot read never blocks a run
        print(f"::warning::ci_slots.py could not count the runs ({e}); letting this one in")
        return 0
    if ok:
        print(f"a slot is free: {why}")
        return 0
    text = DEFERRED.format(why=why)
    log(text)
    print("::notice title=Waiting for a free CI slot::" + text.replace("\n", "%0A"))
    return 1


# ---------- pump: start the waiting runs in a fair order ----------

def over_share(runs: list[dict], now: dt.datetime, limits: dict) -> list[dict]:
    """A pusher's own-started runs beyond their share; to_cancel says which of them end.

    The admit step keeps every pusher within author_runs, so this only finds
    runs of a pull request that changed its own copy of the workflow (or of a
    base from before the admit step). A cancelled run is not lost: the pump
    starts it again in its turn.
    """
    grace = dt.timedelta(minutes=limits["enforce_after_minutes"])
    seen: collections.Counter = collections.Counter()
    out = []
    for run in sorted(runs, key=lambda r: r["id"]):
        if not is_active(run) or run.get("event") != "pull_request" or starter(run) == BOT:
            continue
        seen[pusher(run)] += 1
        if seen[pusher(run)] > limits["author_runs"] and now - when(run["created_at"]) > grace:
            out.append(run)
    return out


def holds_a_machine(jobs: list[dict]) -> bool:
    return any(j.get("status") == "in_progress" for j in jobs)


def to_cancel(over: list[dict], jobs_of, contributor_waits) -> list[int]:
    """Of the runs beyond a share, those to cancel now.

    A run that holds a machine goes on while no contributor waits for one:
    cancelling it helps nobody and throws away what it has done. One whose
    jobs all wait still ends. contributor_waits(who): whether a person who is
    not a maintainer, other than `who`, waits for a machine.
    """
    return [r["id"] for r in over if not holds_a_machine(jobs_of(r["id"])) or contributor_waits(pusher(r))]


def why_stopped(jobs: list[dict]) -> str:
    """`deferred`, `box` (pr_box.py stopped it), `no-machine` or `real` for a test run that ended failed."""
    failed = cancelled = False
    for job in jobs:
        for step in job.get("steps") or []:
            if step.get("name") == ADMIT_STEP and step.get("conclusion") == "failure":
                return "deferred"
            if step.get("name") == BOX_STEP and step.get("conclusion") == "failure":
                return "box"
        if job.get("name") == "ci-ok":
            continue
        if job.get("conclusion") in ("failure", "timed_out"):
            failed = True
        elif job.get("conclusion") == "cancelled":
            # Cancelled after it got a machine: its own time limit ended it.
            if had_a_machine(job):
                failed = True
            else:
                cancelled = True
    return "no-machine" if cancelled and not failed else "real"


def jobs_reader(api, repo: str):
    """The function that reads the jobs of a run's newest attempt, each run once.
    A read that fails gives no jobs, so that run counts like any other."""
    @functools.cache
    def jobs_of(run_id):
        return (api(f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100", check=False) or {}).get("jobs", [])
    return jobs_of


def takes_no_slot(jobs: list[dict]) -> bool:
    """All that is left of the run is Mac jobs, waiting or running, and `ci-ok`.
    Macs are not among our `slots`, and ci-ok, which starts after every other
    job, holds a machine for seconds. A job's labels say what it runs on."""
    left = [j for j in jobs if j.get("status") != "completed"]
    return bool(left) and all(j.get("name") == "ci-ok" or any(x.startswith("macos") for x in j.get("labels") or [])
                              for j in left)


def in_the_way(runs: list[dict], jobs_of) -> list[dict]:
    """The runs that count against pr_runs, contributor_runs and author_runs:
    admit, the pump and the sweep's cancelling all count these."""
    return [r for r in runs if not (is_active(r) and r.get("event") == "pull_request"
                                    and takes_no_slot(jobs_of(r["id"])))]


def box_open(repo: str, number: int) -> bool:
    """Whether the pull request's description now says its checks are green (pr_box.py)."""
    import pr_box
    try:
        pr = pr_box.read(repo, number)
    except (subprocess.CalledProcessError, KeyError, TypeError, ValueError) as e:
        log(f"pump: cannot read the description of #{number} ({type(e).__name__}); it waits")
        return False
    return pr_box.problem(pr) is None and pr_box.waits(pr) is None


def newest_at_head(runs: list[dict]) -> dict[str, dict]:
    """The newest run of each commit."""
    out: dict[str, dict] = {}
    for run in runs:
        sha = run.get("head_sha")
        if sha and (sha not in out or run["id"] > out[sha]["id"]):
            out[sha] = run
    return out


def parked(pr: dict) -> bool:
    """A draft asks for no machine: its author says it is not ready."""
    return bool(pr.get("draft"))


def held(pr: dict) -> bool:
    """Nobody expects this pull request to merge now: a draft, or the label `hold`.

    The label stops merging and nothing else (.github/automerge.yaml). The pump
    tests a labelled pull request and starts its landing gate like any other,
    so it is ready on the day the label comes off; only the alarm, which
    counts what should have merged, leaves it out.
    """
    return parked(pr) or "hold" in {(x.get("name") or "").lower() for x in pr.get("labels") or []}


def waiting(prs: list[dict], runs: list[dict], limits: dict) -> list[dict]:
    """Test runs that may be started again: one for each open pull request
    that is not a draft, whose newest run at its head ended
    cancelled or failed. Whether a failed one waits for a slot or failed its
    tests is read from its jobs later (why_stopped)."""
    at = newest_at_head([r for r in runs if r.get("event") == "pull_request"])
    out = []
    for pr in prs:
        run = at.get(pr["head"]["sha"])
        if run is None or parked(pr) or run.get("status") != "completed":
            continue
        if run.get("conclusion") not in ("cancelled", "failure"):
            continue
        if run.get("run_attempt", 1) >= limits["max_waits"]:
            continue
        out.append({"run": run, "pr": pr["number"], "who": pusher(run),
                    "core": pr.get("author_association") in CORE,
                    "since": run.get("updated_at") or run["created_at"]})
    return out


def turned(cands: list[dict], now: dt.datetime, reads: int) -> list[dict]:
    """The line, begun `reads` further on at every ten minutes, when more wait than can be read."""
    if len(cands) <= reads:
        return cands
    turn = int(now.timestamp() // 600) * reads % len(cands)
    return cands[turn:] + cands[:turn]


def fair(cands: list[dict], runs: list[dict], core_shas: set, limits: dict, confirm, reads: int,
         start=lambda c: True) -> list[dict]:
    """The waiting runs started now, in order.

    Free slots are pr_runs less the test runs going. Maintainers' pull
    requests never take the last contributor_runs slots. Among the rest: a
    pusher under their share before one over it (so the slots are never left
    empty), people who are not maintainers first, then the fewest runs going,
    then the longest wait. core_shas: the head commits of maintainers' open
    pull requests. confirm(run) reads a failed run's jobs and says
    whether it may start; at most `reads` are read, and when more wait than
    that the start of the line turns with the clock so nobody is passed over
    for ever. start(candidate) starts one and says whether it could: a run
    that can't start takes no slot, or it would be picked again on every pass and
    keep everybody behind it waiting.
    """
    going = [r for r in runs if is_active(r) and r.get("event") == "pull_request"]
    count = collections.Counter(pusher(r) for r in going)
    core_going = sum(1 for r in going if r.get("head_sha") in core_shas)
    free = limits["pr_runs"] - len(going)
    left = list(cands)
    # Whose jobs may be read is the start of the line, not whoever has waited longest: a dozen failed runs would
    # otherwise take every read at every sweep.
    readable = {c["run"]["id"] for c in [c for c in cands if c["run"].get("conclusion") != "cancelled"][:reads]}
    out = []
    while free > 0 and left and len(out) < limits["max_starts"]:
        ok = [c for c in left
              if not (c["core"] and core_going >= limits["pr_runs"] - limits["contributor_runs"])]
        if not ok:
            break
        pick = min(ok, key=lambda c: (count[c["who"]] >= limits["author_runs"], c["core"],
                                      count[c["who"]], c["since"], c["run"]["id"]))
        left.remove(pick)
        if pick["run"].get("conclusion") != "cancelled":
            if pick["run"]["id"] not in readable:
                continue
            if not confirm(pick["run"]):
                continue
        if not start(pick):
            continue
        out.append(pick)
        count[pick["who"]] += 1
        core_going += pick["core"]
        free -= 1
    return out


def lanes(prs: list[dict], tests: list[dict], long_runs: list[dict], tests_wait: bool, limits: dict) -> list[dict]:
    """Long-job runs to start: only for a pull request whose test run passed.

    A push leaves its long run skipped (LANE_IF), so no pull request whose
    tests have not passed holds a machine for an hour. One long job runs
    while test runs wait, long_jobs_idle when none does.
    """
    passed = {sha for sha, r in newest_at_head([r for r in tests if r.get("event") == "pull_request"]).items()
              if r.get("status") == "completed" and r.get("conclusion") == "success"}
    mine = [r for r in long_runs if r.get("event") == "pull_request"]
    free = (limits["long_jobs"] if tests_wait else limits["long_jobs_idle"]) - sum(map(is_active, mine))
    at = newest_at_head(mine)
    cands = []
    for pr in prs:
        run = at.get(pr["head"]["sha"])
        if run is None or parked(pr) or pr["head"]["sha"] not in passed or run.get("status") != "completed":
            continue
        if run.get("conclusion") not in ("skipped", "cancelled") or run.get("run_attempt", 1) >= limits["max_attempts"]:
            continue
        cands.append({"run": run, "pr": pr["number"], "who": pusher(run),
                      "core": pr.get("author_association") in CORE,
                      "since": run.get("updated_at") or run["created_at"]})
    cands.sort(key=lambda c: (c["core"], c["since"], c["run"]["id"]))
    return cands[:max(0, free)]


def ask_again(prs: list[dict], gates: list[dict], others: list[dict], holds, limits: dict) -> list[dict]:
    """The runs of trusted-base to start again: another run at the pull request's head ended after it began, and what
    red_runs.py says now does not go with its verdict.

    gates: the runs of trusted-base; others: runs that ended; holds(sha): the exit code of red_runs.py. A red one may
    have another reason too, and then its new run says so. Nothing is asked again before one more run has ended.
    """
    ended: dict[str, str] = {}
    for run in others:
        if red_runs.file_of(run) not in REQUIRED and run.get("conclusion") != "skipped":
            ended[run["head_sha"]] = max(ended.get(run["head_sha"], ""), run["updated_at"])
    at, out = newest_at_head(gates), []
    for pr in prs:
        run = at.get(pr["head"]["sha"])
        if run is None or parked(pr) or run.get("conclusion") not in ("success", "failure") \
                or run.get("run_attempt", 1) >= limits["max_waits"] or ended.get(run["head_sha"], "") <= run["run_started_at"]:
            continue
        if holds(run["head_sha"]) == (1 if run["conclusion"] == "success" else 0):
            out.append(run)
    return out


def main_needs_run(main_runs: list[dict], tip: str, repo: str, jobs_of,
                   max_attempts: int) -> tuple[str, int | None] | None:
    """(why main needs a test run, the run to finish or None for a new one), or None.

    main_runs: the test workflow's runs on main, newest first. Main's newest
    commit must get a verdict: a run that was cancelled, or failed only
    because a machine never came, says nothing. Of the second kind only the
    jobs that got no machine are started again, at most max_attempts times:
    a whole new run would test the same commit again for each missing machine.
    """
    from automerge_gate import verdict
    mine = [r for r in main_runs if r.get("event") in ("push", "workflow_dispatch")
            and r.get("head_branch") == "main"
            and (r.get("head_repository") or {}).get("full_name") == repo]
    if any(is_active(r) for r in mine):
        return None
    at_tip = [r for r in mine if r.get("head_sha") == tip]
    if not at_tip:
        return "main's newest commit has no run", None
    newest = max(at_tip, key=lambda r: r["id"])
    if newest.get("conclusion") == "success":
        return None
    if newest.get("conclusion") == "failure":
        if verdict(jobs_of(newest["id"])) is not None or newest.get("run_attempt", 1) >= max_attempts:
            return None
        return "a job of main's newest commit got no machine", newest["id"]
    return "the run of main's newest commit was cancelled", None


def pump(repo: str, dry_run: bool, now: dt.datetime | None = None, api=None) -> int:
    api = api or gh
    now = now or dt.datetime.now(dt.timezone.utc)
    limits, _ = load_budget(BUDGET.read_text(encoding="utf-8"))
    tests = []
    for page in (1, 2, 3):
        tests += api(f"repos/{repo}/actions/workflows/{TESTS}/runs?event=pull_request&per_page=100&page={page}")["workflow_runs"]
    long_runs = []
    for page in (1, 2, 3):
        got = (api(f"repos/{repo}/actions/workflows/{LANE}/runs?event=pull_request&per_page=100&page={page}", check=False)
               or {}).get("workflow_runs", [])
        long_runs += got
        if len(got) < 100:
            break
    prs = []
    for page in (1, 2, 3):
        got = api(f"repos/{repo}/pulls?state=open&per_page=100&page={page}")
        prs += got
        if len(got) < 100:
            break

    def post(path, *fields):
        if not dry_run:
            api(path, "-X", "POST", *fields, check=False)

    jobs_of = jobs_reader(api, repo)
    cands = waiting(prs, tests, limits)
    cands = turned(cands, now, limits["max_job_reads"])
    core_shas = {p["head"]["sha"] for p in prs if p.get("author_association") in CORE}

    def start(c):
        """False when the run cannot be started again. For a pull request with conflicts GitHub answers 403, or
        201 and starts nothing, so that is asked first."""
        name = f"the tests of #{c['pr']} ({c['who']}), run {c['run']['id']}"
        if (api(f"repos/{repo}/pulls/{c['pr']}", check=False) or {}).get("mergeable") is False:
            log(f"pump: skipping {name}: it has conflicts with main")
            return False
        path = f"repos/{repo}/actions/runs/{c['run']['id']}/rerun-failed-jobs"
        if not dry_run and api(path, "-X", "POST", check=False) is None:
            log(f"pump: GitHub refuses to start {name}")
            return False
        log(f"pump: starting {name}")
        return True

    number_of = {c["run"]["id"]: c["pr"] for c in cands}

    def may_start(run):
        why = why_stopped(jobs_of(run["id"]))
        return box_open(repo, number_of[run["id"]]) if why == "box" else why != "real"

    going = in_the_way(tests, jobs_of)

    @functools.cache
    def contributor_waits(who):
        if any(r.get("event") == "pull_request" and is_active(r) and r.get("status") != "in_progress"
               and r.get("head_sha") not in core_shas and pusher(r) != who for r in going):
            return True
        line = [c for c in cands if not c["core"] and c["who"] != who]
        return any(c["run"].get("conclusion") == "cancelled" or may_start(c["run"])
                   for c in line[:limits["max_job_reads"]])

    over = over_share(going, now, limits)
    cancelled = to_cancel(over, jobs_of, contributor_waits)
    for run in over:
        name = f"run {run['id']}: its pusher is over their share of {limits['author_runs']}"
        if run["id"] not in cancelled:
            log(f"pump: leaving {name}, but it holds a machine and no contributor waits for one")
            continue
        log(f"pump: cancelling {name}")
        post(f"repos/{repo}/actions/runs/{run['id']}/cancel")

    starts = fair(cands, going, core_shas, limits, may_start, limits["max_job_reads"], start)
    log(f"pump: {sum(map(is_active, tests))} test run(s) going, {sum(map(is_active, going))} of them in a slot, "
        f"{len(cands)} ended without a verdict or failed, started {len(starts)}")
    for c in lanes(prs, tests, long_runs, len(cands) > len(starts), limits):
        log(f"pump: starting the long job of #{c['pr']} ({c['who']}), run {c['run']['id']}")
        post(f"repos/{repo}/actions/runs/{c['run']['id']}/rerun")

    def listed(query, pages=(1, 2, 3)):
        return [run for page in pages for run in (api(f"repos/{repo}/actions/{query}&per_page=100&page={page}", check=False)
                                                  or {}).get("workflow_runs", [])]

    gates = listed("workflows/trusted-base.yml/runs?status=completed")
    others = listed("runs?event=pull_request&status=completed") + listed("runs?event=workflow_dispatch&status=completed", (1,))
    for run in ask_again(prs, gates, others, lambda sha: red_runs.main([repo, sha], lambda path: [api(path)]), limits):
        log(f"pump: starting trusted-base again at {run['head_sha'][:9]}, run {run['id']}: the other runs there have ended")
        post(f"repos/{repo}/actions/runs/{run['id']}/rerun")
    main_runs = (api(f"repos/{repo}/actions/workflows/{TESTS}/runs?branch=main&per_page=30", check=False)
                 or {}).get("workflow_runs", [])
    tip = ((api(f"repos/{repo}/git/ref/heads/main", check=False) or {}).get("object") or {}).get("sha")
    need = tip and main_needs_run(main_runs, tip, repo, jobs_of, limits["max_waits"])
    if need:
        why, unfinished = need
        log(f"pump: starting a run on main: {why}")
        if unfinished:
            post(f"repos/{repo}/actions/runs/{unfinished}/rerun-failed-jobs")
        else:
            post(f"repos/{repo}/actions/workflows/{TESTS}/dispatches", "-f", "ref=main")
    return 0


# ---------- watch: the alarm ----------

def stalled(prs: list[dict], tests: list[dict], last_merge: dt.datetime, now: dt.datetime, limits: dict) -> list[int]:
    """The pull requests that have been green for stall_hours while nothing
    merged for as long; empty when merging is not stalled."""
    limit = dt.timedelta(hours=limits["stall_hours"])
    if now - last_merge < limit:
        return []
    at = newest_at_head([r for r in tests if r.get("event") == "pull_request"])
    out = []
    for pr in prs:
        run = at.get(pr["head"]["sha"])
        if run is None or held(pr) or run.get("status") != "completed" or run.get("conclusion") != "success":
            continue
        if now - when(run.get("updated_at") or run["created_at"]) >= limit:
            out.append(pr["number"])
    return sorted(out)


def keep_issue(repo: str, title: str, body: str | None, dry_run: bool, api, close_note: str = "") -> None:
    """One issue with this title: opened or rewritten with body, closed when body is None."""
    found = [i for i in api(f"repos/{repo}/issues?state=open&creator={BOT}&per_page=100", check=False) or []
             if i.get("title") == title and "pull_request" not in i]
    if dry_run:
        return
    if body is None:
        for issue in found:
            api(f"repos/{repo}/issues/{issue['number']}/comments", "-X", "POST", "-f", f"body={close_note}", check=False)
            api(f"repos/{repo}/issues/{issue['number']}", "-X", "PATCH", "-f", "state=closed", check=False)
    elif found:
        api(f"repos/{repo}/issues/{found[0]['number']}", "-X", "PATCH", "-f", f"body={body}", check=False)
    else:
        api(f"repos/{repo}/issues", "-X", "POST", "-f", f"title={title}", "-f", f"body={body}", check=False)


def watch(repo: str, dry_run: bool, now: dt.datetime | None = None, api=None) -> int:
    api = api or gh
    now = now or dt.datetime.now(dt.timezone.utc)
    limits, _ = load_budget(BUDGET.read_text(encoding="utf-8"))
    tip = api(f"repos/{repo}/commits/main")
    last = when(tip["commit"]["committer"]["date"])
    tests = api(f"repos/{repo}/actions/workflows/{TESTS}/runs?event=pull_request&per_page=100")["workflow_runs"]
    prs = api(f"repos/{repo}/pulls?state=open&per_page=100")
    green = stalled(prs, tests, last, now, limits)
    if not green:
        log("watch: merging is not stalled")
        keep_issue(repo, STALL_TITLE, None, dry_run, api, "A commit reached main, or no green pull request waits any more.")
        return 0
    hours = int((now - last).total_seconds() // 3600)
    body = "\n".join([
        f"Nothing has reached main for {hours} hours (limit: {limits['stall_hours']}), and these pull requests "
        f"have had passing tests on their newest commit for at least {limits['stall_hours']} hours:", "",
        *[f"- #{n}" for n in green], "",
        "Either the merge bot is stuck (look at the newest runs of the `automerge` workflow, at the variable "
        "`AUTOMERGE`, and at the newest `antt` run on main), or each of these waits for a maintainer.", "",
        f"main's newest commit: {tip['sha'][:9]}. This issue is rewritten by `.github/scripts/ci_slots.py watch` "
        "and closes by itself when a commit reaches main.",
    ])
    log(f"watch: merging has stalled for {hours} h; {len(green)} green pull request(s) wait")
    keep_issue(repo, STALL_TITLE, body, dry_run, api)
    return 0


# ---------- report: who and what uses the machines ----------

def minutes(job: dict) -> tuple[float, float]:
    """(minutes on a machine, minutes waited for one) of a job."""
    if not job.get("started_at") or job.get("conclusion") == "skipped":
        return 0.0, 0.0
    start = when(job["started_at"])
    made = when(job["created_at"]) if job.get("created_at") else start
    end = when(job["completed_at"]) if job.get("completed_at") else start
    if not had_a_machine(job):
        # It never got a machine: all of it was waiting.
        return 0.0, max(0.0, (end - made).total_seconds() / 60)
    return max(0.0, (end - start).total_seconds() / 60), max(0.0, (start - made).total_seconds() / 60)


def usage(rows: list[tuple[dict, list[dict]]], limits: dict, total_runs: int) -> str:
    """The report, as Markdown. rows: (run, its jobs)."""
    by_who: collections.Counter = collections.Counter()
    by_job: collections.Counter = collections.Counter()
    by_branch: collections.Counter = collections.Counter()
    waits: dict[str, list[float]] = collections.defaultdict(list)
    count: collections.Counter = collections.Counter()
    for run, jobs in rows:
        for job in jobs:
            ran, waited = minutes(job)
            name = re.sub(r" \(part \d+\)$", " (part N)", job.get("name") or "?")
            key = f"{run.get('name')}: {name}"
            by_who[pusher(run)] += ran
            by_job[key] += ran
            by_branch[f"{pusher(run)}: {run.get('head_branch')}"] += ran
            if job.get("started_at") and job.get("conclusion") != "skipped":
                waits[key].append(waited)
                count[key] += 1
    total = sum(by_who.values())
    out = [f"Machine time of the last 24 hours: {total:.0f} job-minutes in {len(rows)} run(s) "
           f"(read {len(rows)} of {total_runs}; {limits['slots']} jobs run at once, so a day holds "
           f"{limits['slots'] * 1440} job-minutes).", ""]

    def table(title, head, lines):
        out.extend([f"### {title}", "", head, "|---|---:|" + ("---:|" * (head.count("|") - 3)), *lines, ""])

    table("By pusher", "| pusher | job-minutes |",
          [f"| {who} | {m:.0f} |" for who, m in by_who.most_common(15)])
    table("By job", "| workflow: job | job-minutes | jobs | median wait for a machine (min) |",
          [f"| {k} | {m:.0f} | {count[k]} | {sorted(waits[k])[len(waits[k]) // 2]:.1f} |"
           for k, m in by_job.most_common(20) if count[k]])
    table("By branch", "| pusher: branch | job-minutes |",
          [f"| {k} | {m:.0f} |" for k, m in by_branch.most_common(15)])
    return "\n".join(out)


def broken(runs: list[dict], limits: dict) -> list[tuple[str, str, int]]:
    """Workflows that failed every time they ran, by the event that started them.

    A pull request's run fails when the change is wrong, and so does a run of
    any other branch, pushed or started by hand: a trial is there to fail until
    the change is right. Those say nothing about the workflow. A run of main,
    on a schedule, an issue, a push or by hand, has only the workflow or main
    itself to blame: failing each time, with not one run that passed, means it
    is broken and nobody is looking."""
    counts: dict[tuple[str, str], collections.Counter] = {}
    for run in runs:
        if run.get("event") in ("pull_request", "pull_request_target", "dynamic"):
            continue
        if run.get("head_branch") != "main":
            continue
        key = (str(run.get("path") or run.get("name")), str(run.get("event")))
        counts.setdefault(key, collections.Counter())[run.get("conclusion")] += 1
    return sorted((path, event, c["failure"]) for (path, event), c in counts.items()
                  if c["failure"] >= limits["broken_after_failures"] and not c["success"])


def broken_text(found: list[tuple[str, str, int]]) -> str | None:
    if not found:
        return None
    return ("In the last 24 hours each of these failed every time it ran on main, and not once passed:\n\n"
            + "\n".join(f"- `{path}` on `{event}`: {n} failed runs" for path, event, n in found)
            + "\n\nOpen one failed run of each, fix the cause, and this issue closes itself with the next report.")


def always_failing(repo: str, since: str, limits: dict, api) -> list[tuple[str, str, int]]:
    """broken(), fed with main's failed runs since then and, for each workflow
    they name, one run that passed if there is one. The day's first thousand
    runs are nearly all pull requests' on a busy day, so the failed ones are
    asked for by themselves."""
    failed = []
    for page in range(1, 4):
        got = (api(f"repos/{repo}/actions/runs?status=failure&branch=main&created=%3E%3D{since}&per_page=100&page={page}",
                   check=False) or {}).get("workflow_runs", [])
        failed += got
        if len(got) < 100:
            break
    passed = []
    for path, event, _ in broken(failed, limits):
        name = path.rsplit("/", 1)[-1]
        passed += (api(f"repos/{repo}/actions/workflows/{name}/runs?status=success&event={event}"
                       f"&branch=main&created=%3E%3D{since}&per_page=1", check=False) or {}).get("workflow_runs", [])
    return broken(failed + passed, limits)


def job_limits(text: str) -> list[tuple[str, str, int]]:
    """(the name as written, a pattern for the names GitHub shows, the time limit) of each job that has one."""
    out = []
    for job, block in job_blocks(text).items():
        shown, limit = job_key(block, "name") or job, job_minutes(block)
        if limit is not None:
            out.append((shown, ".*".join(map(re.escape, re.split(r"\$\{\{.*?\}\}", shown))), limit))
    return out


def ended_by_limit(text: str, jobs: list[dict]) -> bool:
    """Whether one of a run's jobs used all of its time limit. text: the run's workflow file."""
    return any(re.fullmatch(pattern, job.get("name") or "") and minutes(job)[0] >= limit
               for _, pattern, limit in job_limits(text) for job in jobs)


def near_limit(rows: list[tuple[dict, list[dict]]], texts: dict[str, str], limits: dict) -> list[tuple[str, str, float, int]]:
    """Required jobs whose slowest run used too much of their time limit.

    A limit set to a job's usual time cuts it on the first slow machine, and
    a required check goes red with nothing wrong. rows: (run, its jobs);
    texts: workflow file -> its text. A failed run may have stopped early, so
    only runs that passed count, and those the limit itself ended."""
    rules = [(name, *rule) for name, text in texts.items() for rule in job_limits(text)]
    slowest: dict[tuple[str, str, int], float] = {}
    for run, jobs in rows:
        for name, shown, pattern, limit in rules:
            if str(run.get("path", "")).rsplit("/", 1)[-1] != name:
                continue
            took = [minutes(j)[0] for j in jobs if re.fullmatch(pattern, j.get("name") or "")
                    and (j.get("conclusion") == "success" or minutes(j)[0] >= limit)]
            slowest[name, shown, limit] = max([slowest.get((name, shown, limit), 0.0), *took])
    return sorted((name, shown, took, limit) for (name, shown, limit), took in slowest.items()
                  if took * 100 > limit * limits["near_limit_percent"])


def near_limit_text(found: list[tuple[str, str, float, int]], limits: dict) -> str | None:
    if not found:
        return None
    return (f"In the last 24 hours each of these took more than {limits['near_limit_percent']} % of its time limit, "
            "so a slow machine can cut it and turn a required check red with nothing wrong:\n\n"
            + "\n".join(f"- `{name}`, {shown}: {took:.0f} of {limit} minutes" for name, shown, took, limit in found)
            + "\n\nMake the job shorter or raise its `timeout-minutes`; this issue closes itself with the next report.")


def report(repo: str, dry_run: bool, now: dt.datetime | None = None, api=None) -> int:
    api = api or gh
    now = now or dt.datetime.now(dt.timezone.utc)
    limits, _ = load_budget(BUDGET.read_text(encoding="utf-8"))
    since = (now - dt.timedelta(hours=24)).strftime("%Y-%m-%dT%H:%M:%SZ")
    runs = []
    for page in range(1, 11):
        got = (api(f"repos/{repo}/actions/runs?created=%3E%3D{since}&per_page=100&page={page}", check=False)
               or {}).get("workflow_runs", [])
        runs += got
        if len(got) < 100:
            break
    # A run that was skipped or replaced while it waited used no machine.
    worth = [r for r in runs if r.get("conclusion") != "skipped" and r.get("event") != "dynamic"]
    rows = []
    for run in worth[:limits["report_job_reads"]]:
        jobs = (api(f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100", check=False) or {}).get("jobs", [])
        rows.append((run, jobs))
    going = collections.Counter(f"{r.get('name')} ({pusher(r)})" for r in runs if is_active(r))
    text = usage(rows, limits, len(worth)) + "\n### Waiting or running now\n\n" + (
        "\n".join(f"- {k}: {n}" for k, n in going.most_common(20)) or "- nothing") + (
        f"\n\nWritten {now:%Y-%m-%d %H:%M} UTC by `.github/scripts/ci_slots.py report`; "
        "the numbers are set in `.github/ci-budget.yaml`.")
    log(text)
    keep_issue(repo, REPORT_TITLE, text, dry_run, api)
    keep_issue(repo, BROKEN_TITLE, broken_text(always_failing(repo, since, limits, api)), dry_run, api,
               "No workflow failed every time in the last 24 hours.")
    texts = {name: (WORKFLOWS / name).read_text(encoding="utf-8") for name in REQUIRED}
    keep_issue(repo, CLOSE_TITLE, near_limit_text(near_limit(rows, texts, limits), limits), dry_run, api,
               "No required job came close to its time limit in the last 24 hours.")
    return 0


# ---------- check: every workflow keeps to its budget ----------

def events(text: str) -> set[str]:
    found, inside = set(), False
    for line in text.splitlines():
        if re.match(r"[A-Za-z0-9_'\"-]+:", line):
            inside = line.startswith(("on:", "'on':", '"on":'))
        elif inside and (m := re.match(r"  ([a-z_]+):", line)):
            found.add(m[1])
    return found


def job_blocks(text: str) -> dict[str, str]:
    """Each job's own lines, by job id."""
    out: dict[str, list[str]] = {}
    current, inside = None, False
    for line in text.splitlines():
        if re.match(r"[A-Za-z0-9_'\"-]+:", line):
            inside, current = line.startswith("jobs:"), None
        elif inside and (m := re.fullmatch(r"  ([A-Za-z0-9_-]+):\s*(?:#.*)?", line)):
            current = out.setdefault(m[1], [])
        elif current is not None:
            current.append(line)
    return {k: "\n".join(v) for k, v in out.items()}


def job_key(block: str, key: str) -> str | None:
    m = re.search(rf"^    {re.escape(key)}:[ \t]*(.*)$", block, re.M)
    return None if m is None else m[1].split(" #")[0].strip()


def job_minutes(block: str) -> int | None:
    val = job_key(block, "timeout-minutes")
    return int(val) if val and val.isdigit() else None


def job_needs(block: str) -> set[str]:
    return set(re.findall(r"[A-Za-z0-9_-]+", job_key(block, "needs") or ""))


def pull_paths(text: str) -> list[str] | None:
    """The `paths:` of the pull_request trigger, or None when it has none."""
    m = re.search(r"^  pull_request:[ \t]*\n((?:(?:    .*)?\n)*)", text, re.M)
    if not m:
        return None
    p = re.search(r"^    paths:[ \t]*(\[.*\])?[ \t]*\n((?:      .*\n)*)", m[1], re.M)
    if not p:
        return None
    return re.findall(r"""["']([^"']+)["']""", (p[1] or "") + p[2])


def workflow_problems(name: str, text: str, kind: str, limits: dict) -> list[str]:
    out = []
    blocks = job_blocks(text)
    on = events(text)
    pulls = "pull_request" in on
    times = {job: job_minutes(block) for job, block in blocks.items()}
    light, long = limits["light_minutes"], limits["long_minutes"]

    def over(limit):
        return sorted(job for job, t in times.items() if t is None or t > limit)

    for job, block in blocks.items():
        if re.search(r"^      matrix:", block, re.M) and pulls:
            m = re.search(r"^      max-parallel: (\d+)\s*(?:#.*)?$", block, re.M)
            if not m or int(m[1]) > limits["matrix_parallel"]:
                out.append(f"{name}: the matrix of job `{job}` needs `max-parallel` of at most "
                           f"{limits['matrix_parallel']}, or one push takes a machine for every part at once")
    if kind == "no-pr":
        if pulls:
            out.append(f"{name}: listed as no-pr but runs on pull_request; give it a kind that has a budget")
    elif kind == "light":
        for job in over(light):
            out.append(f"{name}: job `{job}` may run over {light} minutes; a light workflow's jobs are short")
    elif kind == "tests":
        gates = [job for job, block in blocks.items() if ADMIT_CALL in block and f"- name: {ADMIT_STEP}\n" in block + "\n"]
        if len(gates) != 1:
            out.append(f"{name}: exactly one job must ask for a slot (the step `{ADMIT_STEP}`)")
        else:
            gate = blocks[gates[0]]
            steps = gate[gate.find("\n    steps:"):]
            if not steps.lstrip("\n").splitlines()[1:2] == [f"      - name: {ADMIT_STEP}"]:
                out.append(f"{name}: the slot step must be the first step of `{gates[0]}`, before any checkout")
            for job, block in blocks.items():
                if job != gates[0] and gates[0] not in job_needs(block):
                    out.append(f"{name}: job `{job}` does not need `{gates[0]}`, so it starts before a slot is free")
        for job in over(long):
            out.append(f"{name}: job `{job}` may run over {long} minutes; a long job goes in a workflow of kind `long`")
    elif kind == "long":
        for job in over(light):
            if LANE_IF not in (job_key(blocks[job], "if") or ""):
                out.append(f"{name}: long job `{job}` must say `if: {LANE_IF}`, so a push starts it on no machine")
    elif kind == "gated":
        for job in over(light):
            if not job_needs(blocks[job]) or "needs." not in (job_key(blocks[job], "if") or ""):
                out.append(f"{name}: long job `{job}` must wait for its gate job (`needs:` and an `if:` on its output)")
    elif kind == "own-file":
        if pulls and pull_paths(text) != [f".github/workflows/{name}"]:
            out.append(f"{name}: may run on a pull request only for `paths: [\".github/workflows/{name}\"]`")
    elif kind == "paths":
        paths = pull_paths(text)
        if pulls and (not paths or any(p.startswith("*") for p in paths)):
            out.append(f"{name}: must name the `paths:` a pull request has to change to start it")
        for job in over(long):
            out.append(f"{name}: job `{job}` may run over {long} minutes")
    else:
        out.append(f"{name}: unknown kind `{kind}` in ci-budget.yaml (one of {', '.join(KINDS)})")
    return out


def check(workflows: Path = WORKFLOWS, budget: Path = BUDGET) -> list[str]:
    try:
        limits, kinds = load_budget(budget.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        return [str(e)]
    out = []
    if limits["contributor_runs"] >= limits["pr_runs"] or limits["author_runs"] > limits["pr_runs"]:
        out.append("ci-budget.yaml: contributor_runs must be under pr_runs, and author_runs at most pr_runs")
    if limits["pr_runs"] * limits["matrix_parallel"] + limits["long_jobs"] > limits["slots"]:
        out.append("ci-budget.yaml: pr_runs x matrix_parallel + long_jobs is more than slots, so short jobs "
                   "(the merge bot, ci-ok) would wait behind tests again")
    files = {p.name: p for p in sorted(workflows.glob("*.y*ml"))}
    for name in sorted(files.keys() - kinds.keys()):
        out.append(f"{name}: not listed under `workflows:` in .github/ci-budget.yaml; every workflow "
                   "says how it takes machines")
    for name in sorted(kinds.keys() - files.keys()):
        out.append(f"ci-budget.yaml: lists {name}, which is not a workflow")
    for name in sorted(files.keys() & kinds.keys()):
        out += workflow_problems(name, files[name].read_text(encoding="utf-8"), kinds[name], limits)
    return out


# ---------- plumbing ----------

def log(line: str) -> None:
    print(line)
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if path:
        with open(path, "a", encoding="utf-8") as f:
            f.write(line + "\n\n")


def gh(path: str, *args: str, check: bool = True):
    out = subprocess.run(["gh", "api", path, *args], capture_output=True, text=True)
    if out.returncode != 0:
        if check:
            raise RuntimeError(f"gh api {path.split('?')[0]}: {out.stderr.strip()[:200]}")
        print(f"gh api {path.split('?')[0]} failed: {out.stderr.strip()[:200]}", file=sys.stderr)
        return None
    return json.loads(out.stdout) if out.stdout.strip() else {}


def main(argv: list[str]) -> int:
    cmd = argv[1] if len(argv) == 2 else ""
    if cmd == "check":
        out = check()
        for line in out:
            print(line, file=sys.stderr)
        if not out:
            print("ci slots: every workflow is listed in ci-budget.yaml and keeps to its kind")
        return 1 if out else 0
    if cmd == "admit":
        return admit_main()
    repo = os.environ.get("GH_REPO", "")
    dry = os.environ.get("DRY_RUN") == "true"
    if cmd in ("pump", "watch", "report"):
        if not repo:
            sys.exit("GH_REPO is not set")
        return {"pump": pump, "watch": watch, "report": report}[cmd](repo, dry)
    sys.exit(__doc__)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
