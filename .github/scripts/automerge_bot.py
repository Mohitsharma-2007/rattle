#!/usr/bin/env python3
"""The auto-merge bot: approve first-time CI runs, merge what the gate passes,
and keep REDTEST-CHECKLIST.yaml fresh after a merge.

Run by .github/workflows/automerge.yml from a checkout of main, with
GITHUB_TOKEN in GH_TOKEN. It reads PRs as data (git objects and API JSON) and
never runs a file from one. The decisions are automerge_gate.py's; this file
only gathers the inputs and acts on the verdicts.

Usage: automerge_bot.py approve-ci | boxes | merge | reconcile
Environment: GH_REPO (owner/name), AUTOMERGE (`on` to act), DRY_RUN (`true`
to only report), GITHUB_STEP_SUMMARY (optional).
"""
import datetime as dt
import json
import os
import subprocess
import sys
import time
from pathlib import Path

import automerge_gate as G
import pr_box
import review_hold
import tree_checks
import trusted_base

ROOT = G.ROOT
REPO = os.environ.get("GH_REPO", "")
MARK = "<!-- automerge -->"
CI_MARK = "<!-- automerge-ci:"
BOX_RUN_MINUTES = 60  # a run the box stops ends in minutes, unless its last job waits for a runner
BOX_MARK = "<!-- automerge-box -->"
BOX_STEP = "Its author ran tools/check.py (the line in the description)"  # its name in every workflow
MERGED_MARK = "<!-- automerge-merged -->"
CLEARED = "Update: the earlier reasons have cleared. Nothing blocks this PR on the bot's side now."
CONFLICT_MARK = "<!-- automerge-conflict -->"
CONFLICT_GONE = "Update: this pull request no longer conflicts with main."


def log(msg):
    print(msg, flush=True)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as fh:
            fh.write(msg + "\n")


def gh(*args, data=None):
    """`gh api` returning parsed JSON (or None for an empty answer)."""
    cmd = ["gh", "api", "-H", "Accept: application/vnd.github+json", *args]
    out = subprocess.run(cmd, check=True, capture_output=True, text=True,
                         input=json.dumps(data) if data is not None else None).stdout
    return json.loads(out) if out.strip() else None


def gh_pages(path):
    out = subprocess.run(["gh", "api", "--paginate", "--slurp", path], check=True,
                         capture_output=True, text=True).stdout
    pages = json.loads(out)
    items = []
    for p in pages:
        items.extend(p if isinstance(p, list) else p.get("workflow_runs", p.get("check_runs", [])))
    return items


def git(*args, check=True):
    return subprocess.run(["git", *args], cwd=ROOT, check=check, capture_output=True, text=True)


def acting():
    return os.environ.get("AUTOMERGE") == "on" and os.environ.get("DRY_RUN") != "true"


def now():
    return dt.datetime.now(dt.timezone.utc)


def since(hours, moment=None):
    return ((moment or now()) - dt.timedelta(hours=hours)).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_time(s):
    return dt.datetime.strptime(s, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=dt.timezone.utc)


# ---------- inputs ----------

def base_context():
    policy = G.load_policy((ROOT / ".github/automerge.yaml").read_text())
    owners = G.owner_rules((ROOT / ".github/CODEOWNERS").read_text())
    tree_lower, hosts = G.tree_context("origin/main")
    return {"policy": policy, "owners": owners, "tree_lower": tree_lower, "known_hosts": hosts,
            "switch": os.environ.get("AUTOMERGE", "")}


def open_prs():
    return gh_pages(f"repos/{REPO}/pulls?state=open&per_page=100")


def fetch_head(number):
    git("fetch", "--quiet", "--no-tags", "origin", f"+refs/pull/{number}/head:refs/pr/{number}")
    return f"refs/pr/{number}"


def read_files(number, policy, head_sha=None):
    """The PR's files, or None. With head_sha, None also when the fetched head is
    another commit: the checks and the merge pin are for head_sha, so the files
    judged must be too."""
    try:
        ref = fetch_head(number)
        if head_sha is not None and git("rev-parse", ref).stdout.strip() != head_sha:
            log(f"  #{number}: head moved during the read; judged next run")
            return None
        return G.collect("origin/main", ref, max_files=policy["max_files"])
    except (subprocess.CalledProcessError, ValueError, UnicodeDecodeError) as e:
        log(f"  #{number}: unreadable ({e})")
        return None


def pr_facts(raw):
    """The gate's view of a PR, from the REST objects."""
    number = raw["number"]
    full = gh(f"repos/{REPO}/pulls/{number}")
    for _ in range(3):  # GitHub computes `mergeable` lazily
        if full.get("mergeable") is not None:
            break
        time.sleep(3)
        full = gh(f"repos/{REPO}/pulls/{number}")
    roles = (ROOT / "MAINTAINERS").read_text(encoding="utf-8")
    held, notes = review_hold.on_pull_request(REPO, number, full["head"]["sha"], roles)
    for line in notes + [why for _, _, why in held]:
        log(f"  #{number}: {line}")
    commits = gh_pages(f"repos/{REPO}/pulls/{number}/commits?per_page=100")
    head = full["head"]
    user = full["user"]
    created = parse_time(full["created_at"])
    pushed = [parse_time(c["commit"]["committer"]["date"]) for c in commits[-1:]
              if c.get("commit", {}).get("committer", {}).get("date")]
    approver = approved_by(number, head["sha"], user, commits, full.get("commits"), roles)
    age_from = max([created] + [min(p, now()) for p in pushed])
    return {
        "number": number, "state": full["state"], "draft": full.get("draft", False),
        "base_ref": full["base"]["ref"], "mergeable": full.get("mergeable"),
        "labels": [x["name"] for x in full.get("labels", [])],
        "changes_requested": bool(held),
        "author_id": user["id"], "author_login": user["login"], "author_type": user["type"],
        "commit_author_ids": [(c.get("author") or {}).get("id") for c in commits],
        "commits": full.get("commits", len(commits)),
        "head_sha": head["sha"], "head_ref": head["ref"],
        "same_repo": (head.get("repo") or {}).get("full_name") == REPO,
        "age_minutes": (now() - age_from).total_seconds() / 60,
        "open_threads": open_threads(number),
        "approved_by_core": approver,
        "approved_by_owner": approver is not None and trusted_base.approved(
            gh_pages(f"repos/{REPO}/commits/{head['sha']}/statuses?per_page=100")),
    }


def approved_by(number, head, author, commits, count, roles):
    """The core maintainer whose approval of this very head lets the bot merge it, or None.

    None too when GitHub did not list every commit: then nobody knows who is on the author's side.
    """
    if count != len(commits):
        return None
    side = {review_hold.login(author)} | {review_hold.login(c.get(part)) for c in commits for part in ("author", "committer")}
    return G.core_approval(gh_pages(f"repos/{REPO}/pulls/{number}/reviews?per_page=100"),
                           review_hold.core_maintainers(roles) | {review_hold.OWNER}, side, head)


THREADS = """query($owner: String!, $name: String!, $number: Int!, $after: String) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    reviewThreads(first: 100, after: $after) {
      nodes { isResolved } pageInfo { hasNextPage endCursor } } } } }"""


def open_threads(number):
    """How many review conversations on the PR are unresolved."""
    owner, name = REPO.split("/")
    count, after = 0, None
    while True:
        args = ["graphql", "-f", f"query={THREADS}", "-f", f"owner={owner}", "-f", f"name={name}",
                "-F", f"number={number}"]
        if after:
            args += ["-f", f"after={after}"]
        page = gh(*args)["data"]["repository"]["pullRequest"]["reviewThreads"]
        count += sum(1 for t in page["nodes"] if not t["isResolved"])
        if not page["pageInfo"]["hasNextPage"]:
            return count
        after = page["pageInfo"]["endCursor"]


def head_checks(sha):
    runs = gh_pages(f"repos/{REPO}/commits/{sha}/check-runs?per_page=100")
    return G.without_replaced([{"name": r["name"], "status": r["status"], "conclusion": r.get("conclusion"),
                                "started": r.get("started_at"), "app": (r.get("app") or {}).get("slug")} for r in runs])


def main_red():
    """True unless the newest finished run of antt.yml on main with a verdict passed ci-ok."""
    runs = G.main_runs(lambda page: (gh(
        f"repos/{REPO}/actions/workflows/antt.yml/runs?branch=main&status=completed"
        f"&per_page=100&page={page}") or {}).get("workflow_runs", []), REPO)
    return G.main_red(runs, REPO,
                      lambda run_id: (gh(f"repos/{REPO}/actions/runs/{run_id}/jobs?per_page=100") or {}).get("jobs", []))


class SearchIncomplete(Exception):
    """GitHub's search timed out and its answer is partial: its counts are not final."""


def merges_today():
    """(per-author counts, total) of the bot's merges in the last 24 hours.

    One clock reading for the whole search: reading the pages and their
    comments takes time, and every page must ask for the same interval, or a
    merge near its edge would count on one page and not on the next. The
    interval is closed at that reading as well: a merge made while the pages
    are read would otherwise join the answer and push an item onto a later
    page, where it would be counted twice. The order is fixed too, so only the
    page number changes from one request to the next. The bot's own merges
    later in this run are added to the counts by hand (merge()).
    """
    start = now()
    cutoff = since(24, start)
    until = start.strftime("%Y-%m-%dT%H:%M:%SZ")
    per, total = {}, 0
    page = 1
    while True:
        found = gh(f"search/issues?q=repo:{REPO}+is:pr+is:merged+merged:{cutoff}..{until}"
                   f"&sort=created&order=asc&per_page=100&page={page}") or {}
        if found.get("incomplete_results"):
            # A timed-out search drops results, so the counts would be too low
            # and the caps would let too many merges through.
            raise SearchIncomplete(f"page {page} of the search answer is incomplete")
        items = found.get("items", [])
        for item in items:
            # Only the bot's own marker counts: anyone can paste the text, and
            # pasted copies would use up the caps and stall the bot.
            if any(MERGED_MARK in (c.get("body") or "") for c in bot_comments(item["number"])):
                total += 1
                per[item["user"]["id"]] = per.get(item["user"]["id"], 0) + 1
        if len(items) < 100:
            return per, total
        page += 1


def bot_comments(number):
    return [c for c in gh_pages(f"repos/{REPO}/issues/{number}/comments?per_page=100")
            if (c.get("user") or {}).get("login") == "github-actions[bot]"]


def say(number, body, mark=MARK):
    """One sticky comment per PR per mark, edited only when its text changes."""
    if not acting():
        log(f"  #{number}: would comment: {body.splitlines()[0]}")
        return
    body = f"{mark}\n{body}"
    for c in bot_comments(number):
        if (c.get("body") or "").startswith(mark):
            if c["body"] != body:
                gh(f"repos/{REPO}/issues/comments/{c['id']}", "-X", "PATCH", "--input", "-",
                   data={"body": body})
            return
    gh(f"repos/{REPO}/issues/{number}/comments", "-X", "POST", "--input", "-", data={"body": body})


def clear(number, mark=MARK, text=CLEARED):
    """Mark an earlier hold comment as cleared, so it no longer reads as blocking."""
    for c in bot_comments(number):
        body = c.get("body") or ""
        if body.startswith(mark + "\n") and text not in body:
            if not acting():
                log(f"  #{number}: would mark the hold comment cleared")
                return
            gh(f"repos/{REPO}/issues/comments/{c['id']}", "-X", "PATCH", "--input", "-",
               data={"body": f"{mark}\n{text}"})
            return


def note_conflict(number, facts):
    """Tell the author of a pull request that conflicts with main in which
    files and whose move it is, and take that back once it merges cleanly.
    True when it conflicts and its author was told.

    GitHub runs no checks on such a pull request and tells its author nothing,
    and the bot's hold comment said only that it could not read the change and
    that the author need not do anything (23 Dec 2026: 46 of 63 open pull
    requests conflicted). This only comments: the verdict is judge()'s.
    """
    if facts["state"] != "open" or facts["draft"] or facts["base_ref"] != "main" or facts["mergeable"] is None:
        return False
    if facts["mergeable"]:
        clear(number, CONFLICT_MARK, CONFLICT_GONE)
        return False
    try:
        ref = fetch_head(number)
        if git("rev-parse", ref).stdout.strip() != facts["head_sha"]:
            return False  # a newer push: judged next run
        files = G.conflicts("origin/main", ref, ROOT)
    except subprocess.CalledProcessError as e:
        log(f"  #{number}: could not list its conflicts ({e})")
        return False
    if not files:
        return False
    say(number, G.conflict_text(files), mark=CONFLICT_MARK)
    return True


def hold_text(reasons):
    approval = ("\n\nFor core maintainers: your approval of this commit is enough. The bot then merges it once every "
                "check has passed." if set(reasons) <= G.BY_APPROVAL else "")
    return ("Thanks! This PR can't merge automatically yet, for this reason:\n\n"
            + G.explain(reasons)
            + "\n\nNothing is wrong with sending it. A maintainer will look at it and land it, "
              "usually within a day, and you keep the credit. You don't need to do anything." + approval)


# ---------- approve-ci ----------

def own_branch(raw):
    """Is this pull request (as the API gives it) the bot's own checklist branch?"""
    return G.is_reconcile({"head_ref": raw["head"]["ref"],
                           "same_repo": (raw["head"].get("repo") or {}).get("full_name") == REPO,
                           "author_login": raw["user"]["login"]})


def approve_ci():
    ctx = base_context()
    waiting = gh_pages(f"repos/{REPO}/actions/runs?status=action_required&per_page=100")
    if not waiting:
        log("approve-ci: no runs wait for approval")
        return 0
    by_head = {p["head"]["sha"]: p for p in open_prs()}
    approved = {}
    for c in gh_pages(f"repos/{REPO}/issues/comments?since={since(24)}&per_page=100"):
        body = c.get("body") or ""
        if (c.get("user") or {}).get("login") == "github-actions[bot]" and CI_MARK in body:
            uid = body.split(CI_MARK, 1)[1].split("-->", 1)[0].strip().split()[0]
            approved[uid] = approved.get(uid, 0) + 1
    total = sum(approved.values())
    done = set()
    for run in waiting:
        raw = by_head.get(run["head_sha"])
        if raw is None:
            log(f"approve-ci: run {run['id']} is for no open PR's current head; left alone")
            continue
        number = raw["number"]
        uid = str(raw["user"]["id"])
        if own_branch(raw):
            # reconcile() starts this branch's checks itself; the runs GitHub holds
            # back for it are spares, and the bot is nobody's first contribution.
            log(f"approve-ci: #{number} run {run['id']} is the bot's own branch; left alone")
            continue
        if run["head_sha"] in done:
            reasons = set()
        else:
            facts = {"author_id": raw["user"]["id"], "author_type": raw["user"]["type"]}
            ctx["author_ci_today"] = approved.get(uid, 0)
            ctx["repo_ci_today"] = total
            files = read_files(number, ctx["policy"], run["head_sha"])
            if files is None and git("rev-parse", f"refs/pr/{number}", check=False).stdout.strip() \
                    not in ("", run["head_sha"]):
                continue  # a newer push has its own run; judge that one
            reasons = G.ci_reasons(facts, files, ctx)
        if reasons:
            log(f"approve-ci: #{number} run {run['id']} held: {sorted(reasons)}")
            say(number, "Thanks! CI for a first contribution waits for a maintainer this time, "
                        "for this reason:\n\n" + G.explain(sorted(reasons))
                + "\n\nA maintainer will start it soon. You don't need to do anything.",
                mark="<!-- automerge-ci-hold -->")
            continue
        log(f"approve-ci: #{number} run {run['id']} approved")
        if acting():
            gh(f"repos/{REPO}/actions/runs/{run['id']}/approve", "-X", "POST")
            if run["head_sha"] not in done:
                gh(f"repos/{REPO}/issues/{number}/comments", "-X", "POST", "--input", "-",
                   data={"body": f"{CI_MARK} {uid} {run['head_sha']} -->\nCI started for {run['head_sha'][:7]}."})
                approved[uid] = approved.get(uid, 0) + 1
                total += 1
        done.add(run["head_sha"])
    return 0


# ---------- boxes ----------

def ran_minutes(run):
    return (parse_time(run["updated_at"]) - parse_time(run["run_started_at"])).total_seconds() / 60


def held_by_the_box(run):
    """Whether pr_box.py is what failed this run."""
    if ran_minutes(run) > BOX_RUN_MINUTES:
        return False  # it got past the first job, so spare the API call
    jobs = gh(f"repos/{REPO}/actions/runs/{run['id']}/jobs?per_page=100")["jobs"]
    return any(s["name"] == BOX_STEP and s["conclusion"] == "failure" for j in jobs for s in j.get("steps") or [])


def boxes():
    """Send back each PR whose description lacks the tools/check.py line, tell one
    that changes protected files that it waits for a maintainer, and start
    again the runs that stopped for either once the reason is gone.

    It only comments and re-runs a run that pr_box.py itself stopped, and that
    run judges the description again, so nothing starts that the gate refuses.
    """
    prs = {p["head"]["sha"]: p for p in open_prs() if pr_box.applies(p)}
    why = {}
    for run in gh_pages(f"repos/{REPO}/actions/runs?event=pull_request&status=failure"
                        f"&created=%3E{since(72)}&per_page=100") if prs else []:
        raw = prs.get(run["head_sha"])
        if raw is None or run.get("run_attempt", 1) > 5:
            continue
        number = raw["number"]
        if why.get(number) or not held_by_the_box(run):
            continue  # one held run is enough to say why
        if number not in why:
            now = pr_box.read(REPO, number)
            why[number] = pr_box.problem(now) or pr_box.waits(now)
            if why[number]:
                log(f"boxes: #{number} waits")
                say(number, "Thanks for this PR! CI has not started and the PR can't merge yet.\n\n" + why[number],
                    mark=BOX_MARK)
        # Editing the description starts trusted-base by itself, and the pump
        # starts the tests once a slot is free (ci_slots.py).
        if why[number] is None and run["name"] not in ("trusted-base", "antt"):
            log(f"boxes: #{number} run {run['id']} ({run['name']}) started again")
            if acting():
                gh(f"repos/{REPO}/actions/runs/{run['id']}/rerun-failed-jobs", "-X", "POST")
    log(f"boxes: {len(why)} PR(s) had runs that waited")
    return 0


# ---------- reconcile ----------

def regenerate():
    """REDTEST-CHECKLIST.yaml as main's own generator writes it for origin/main."""
    git("checkout", "--quiet", "--detach", "origin/main")
    subprocess.run([sys.executable, "-B", ".github/scripts/redtest_checklist.py"], cwd=ROOT,
                   check=True, capture_output=True)
    data = (ROOT / G.RECONCILE_FILE).read_bytes()
    git("checkout", "--quiet", "--", G.RECONCILE_FILE)
    return data


def reconcile_pr():
    for p in open_prs():
        if p["head"]["ref"] == G.RECONCILE_BRANCH and (p["head"].get("repo") or {}).get("full_name") == REPO:
            return p
    return None


def reconcile():
    """Keep one bot PR that brings REDTEST-CHECKLIST.yaml up to date with main."""
    git("fetch", "--quiet", "origin", "main")
    fresh = regenerate()
    current = git("show", f"origin/main:{G.RECONCILE_FILE}").stdout.encode()
    pr = reconcile_pr()
    if fresh == current:
        if pr and acting():
            gh(f"repos/{REPO}/pulls/{pr['number']}", "-X", "PATCH", "--input", "-",
               data={"state": "closed"})
        log("reconcile: the checklist on main is fresh")
        return 0
    if pr:
        branch_file = git("show", f"origin/{G.RECONCILE_BRANCH}:{G.RECONCILE_FILE}", check=False)
        base_ok = git("merge-base", "--is-ancestor", "origin/main", f"origin/{G.RECONCILE_BRANCH}",
                      check=False).returncode == 0
        if branch_file.returncode == 0 and branch_file.stdout.encode() == fresh and base_ok:
            log(f"reconcile: #{pr['number']} is current")
            return 0
    log("reconcile: the checklist on main is stale; refreshing the bot PR")
    if not acting():
        return 0
    git("checkout", "--quiet", "-B", G.RECONCILE_BRANCH, "origin/main")
    (ROOT / G.RECONCILE_FILE).write_bytes(fresh)
    git("add", G.RECONCILE_FILE)
    git("-c", "user.name=github-actions[bot]",
        "-c", "user.email=41898282+github-actions[bot]@users.noreply.github.com",
        "commit", "--quiet", "-m", "REDTEST-CHECKLIST.yaml: regenerate after an auto-merge\n\n"
        "No-lesson: generated by the auto-merge bot from main's own generator.")
    # The bot's own branch, rebuilt from main each time (as upstream-sync does).
    git("push", "--quiet", "--force", "origin", f"HEAD:refs/heads/{G.RECONCILE_BRANCH}")
    git("checkout", "--quiet", "--detach", "origin/main")
    if pr is None:
        made = gh(f"repos/{REPO}/pulls", "-X", "POST", "--input", "-", data={
            "title": "REDTEST-CHECKLIST.yaml: regenerate after an auto-merge",
            "head": G.RECONCILE_BRANCH, "base": "main",
            "body": "The auto-merge bot regenerated the checklist with main's own generator. "
                    "It merges itself once its checks pass.\n\n## Soundness\n\nOne generated file, "
                    "byte for byte what `.github/scripts/redtest_checklist.py` writes for main."})
        number = made["number"]
    else:
        number = pr["number"]
    # Runs started by GITHUB_TOKEN events do not start on their own.
    subprocess.run(["gh", "workflow", "run", "antt.yml", "--ref", G.RECONCILE_BRANCH], check=True)
    subprocess.run(["gh", "workflow", "run", "trusted-base.yml", "--ref", G.RECONCILE_BRANCH,
                    "-f", f"pr={number}"], check=True)
    return 0


def try_reconcile():
    """reconcile(), but a refusal (such as GitHub not letting Actions open a PR) never stops merging.

    False when it was refused: merge() then ends the run red, once the merging is done.
    """
    try:
        reconcile()
        return True
    except subprocess.CalledProcessError as e:
        log(f"reconcile: refused, merging goes on: {(e.stderr or '').strip()[:300]}")
        git("checkout", "--quiet", "--detach", "origin/main", check=False)
        return False


# ---------- merge ----------

def broken_by_merge(head):
    """Whether merging `head` into today's main breaks a quick check of the whole tree.

    Two changes can each pass alone and break one together, such as a new link to a file that main
    has moved since. Main's own copies of the checks run: nothing in the pull request does.
    """
    passed, said = tree_checks.on_merge("origin/main", head, ROOT)
    if not passed:
        log(f"  merged tree: {said[-1500:]}")
    return not passed


def dispatch_main_gates(paths):
    """A merge by GITHUB_TOKEN starts no push runs; start main's gates by hand."""
    wanted = ["antt.yml"]
    if any(p.startswith("antt/") for p in paths):
        wanted += ["platforms.yml", "landing.yml"]
    if any(p.startswith("stack/") for p in paths):
        wanted.append("stack-cloud.yml")
    for wf in wanted:
        subprocess.run(["gh", "workflow", "run", wf, "--ref", "main"], check=True)


def checklist_stale():
    git("fetch", "--quiet", "origin", "main")
    fresh = regenerate()
    return fresh != git("show", f"origin/main:{G.RECONCILE_FILE}").stdout.encode(), fresh


def merge():
    git("fetch", "--quiet", "origin", "main")
    ctx = base_context()
    policy = ctx["policy"]
    ctx["main_red"] = main_red()
    try:
        per_author, total = merges_today()
    except SearchIncomplete as e:
        log(f"merge: holding off this run, no merges: GitHub's search answer is incomplete ({e})")
        return 0
    stale, fresh = checklist_stale()
    ctx["regenerated"] = fresh
    merged = 0
    refused = False
    rows = []
    for raw in sorted(open_prs(), key=lambda p: p["number"]):
        number = raw["number"]
        # Checked before anything is read: past the cap the rest wait for the
        # next run without spending the shared GitHub API budget on facts or
        # conflict notes.
        if merged >= policy["merges_per_run"]:
            rows.append((number, "wait", ["next run"]))
            continue
        try:
            facts = pr_facts(raw)
        except subprocess.CalledProcessError as e:
            rows.append((number, "hold", ["unreadable"]))
            log(f"merge: #{number} unreadable: {e.stderr.strip()[:200]}")
            continue
        reconcile_case = G.is_reconcile(facts)
        conflicting = not reconcile_case and note_conflict(number, facts)
        # A stale REDTEST-CHECKLIST.yaml on main holds nothing: it is one
        # generated file, and the next land-pr or checklist PR refreshes it.
        if reconcile_case:
            facts["based_on_main"] = git("merge-base", "--is-ancestor", "origin/main",
                                         fetch_head(number), check=False).returncode == 0
        files = read_files(number, policy, facts["head_sha"])
        if files is None and git("rev-parse", f"refs/pr/{number}", check=False).stdout.strip() \
                not in ("", facts["head_sha"]):
            facts["moved"] = True
        ctx["author_merges_today"] = per_author.get(facts["author_id"], 0)
        ctx["repo_merges_today"] = total
        verdict, reasons = G.judge(facts, files, head_checks(facts["head_sha"]), ctx)
        if verdict == "auto" and not reconcile_case and broken_by_merge(facts["head_sha"]):
            verdict, reasons = "hold", ["merged-tree"]
        rows.append((number, verdict, reasons))
        if verdict != "auto":
            # A conflict is why the bot could not read it, and its own comment says so.
            durable = [r for r in reasons if r not in G.TRANSIENT and not (conflicting and r == "unreadable")]
            if durable and not reconcile_case:
                say(number, hold_text(durable))
            elif not reconcile_case:
                clear(number)
            continue
        if not acting():
            log(f"merge: #{number} would merge at {facts['head_sha'][:7]}")
            continue
        done = subprocess.run(["gh", "pr", "merge", str(number), "--merge",
                               "--match-head-commit", facts["head_sha"]],
                              capture_output=True, text=True)
        if done.returncode != 0:
            log(f"merge: #{number} refused by GitHub: {done.stderr.strip()[:300]}")
            rows[-1] = (number, "hold", ["refused"])
            continue
        clear(number)
        merged += 1
        total += 1
        per_author[facts["author_id"]] = per_author.get(facts["author_id"], 0) + 1
        if not reconcile_case:
            gh(f"repos/{REPO}/issues/{number}/comments", "-X", "POST", "--input", "-", data={
                "body": f"{MERGED_MARK}\nMerged automatically at {facts['head_sha'][:7]}: every check "
                        "passed and the auto-merge gate found nothing to hold. Thank you, "
                        f"@{facts['author_login']}! The commits are yours, as you wrote them."})
        stale, fresh = checklist_stale()
        ctx["regenerated"] = fresh
        if stale:
            refused = not try_reconcile()
        dispatch_main_gates([f["path"] for f in files or []])
    log("| PR | verdict | reasons |\n|---|---|---|")
    for number, verdict, reasons in rows:
        log(f"| #{number} | {verdict} | {', '.join(reasons)} |")
    if stale:
        refused = not try_reconcile()
    return 1 if refused else 0


if __name__ == "__main__":
    if not REPO:
        sys.exit("GH_REPO is not set")
    table = {"approve-ci": approve_ci, "boxes": boxes, "merge": merge, "reconcile": reconcile}
    if len(sys.argv) != 2 or sys.argv[1] not in table:
        sys.exit(__doc__)
    sys.exit(table[sys.argv[1]]())
