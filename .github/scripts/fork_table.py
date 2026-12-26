"""Rebuild the site's fork comparison table from the GitHub API.

The page ranks the forks of Rattle and reads Open Rattle's own numbers from
the first row. This script keeps that table honest: it ranks every fork of
anthropics/rattle by commits on its default branch that upstream lacks
(and, for another fork, that we lack too: ours need not be in that fork list),
writes the top rows between the forks markers in the page, and fails
when openrattleorg/rattle is not first, so the deploy stops instead of
publishing another fork's numbers as ours. It also writes our own numbers (commits ahead,
contributors, merged pull requests, stars) and the time of the build
between the stats markers, and into every other element of the page that
carries data-stat="KEY".

Which numbers there are, their words and their format come from
tools/site-stats/numbers.json: a new number is a line there, and a new
place to show one is an element with data-stat. No count is typed by hand.

These are the numbers the page starts with. In the browser,
site/live-stats.js replaces them with newer ones (stats.json, which
tools/site-stats writes about every six minutes, then GitHub itself when that
file is old), and leaves them alone when it can read neither. The README
holds no count: it links to the text table the same job writes from stats.json
(README.md of openrattleorg/stats). No table anywhere is a picture.

Usage: fork_table.py [PAGE]   (default site/index.html; needs gh, GH_TOKEN)
"""
import html
import json
import re
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
UPSTREAM = "anthropics/rattle"
OURS = "openrattleorg/rattle"
START, END = "<!-- forks:start -->", "<!-- forks:end -->"
STATS_START, STATS_END = "<!-- stats:start -->", "<!-- stats:end -->"
TOP = 10
NUMBERS = json.loads((ROOT / "tools/site-stats/numbers.json").read_text(encoding="utf-8"))["numbers"]
# How a count is written; site/live-stats.js has the same two under the same names.
FORMATS = {"plain": str, "grouped": lambda n: f"{n:,}"}
STAT = re.compile(r'(<([a-z0-9]+)\b[^<>]*?\sdata-stat="([^"]*)")(?: data-format="[^"]*")?([^<>]*>)[^<]*(</\2>)')


def gh_pages(path, tries=3, every=True):
    """Every page of a GET (or only the first), retried when GitHub says to wait (rate limit or a 5xx)."""
    for attempt in range(tries):
        run = subprocess.run(["gh", "api", *(["--paginate", "--slurp"] if every else []), path],
                             capture_output=True, text=True)
        if run.returncode == 0:
            return json.loads(run.stdout) if every else [json.loads(run.stdout)]
        print(f"gh api {path}: {run.stderr.strip()[:300]}", file=sys.stderr)
        if attempt + 1 < tries and wait_for(run.stderr):
            continue
        raise subprocess.CalledProcessError(run.returncode, run.args, run.stdout, run.stderr)


def wait_for(err):
    """Sleep until GitHub will answer again; False when the error is not one to wait out."""
    err = err.lower()
    if "rate limit" in err:
        reset = json.loads(subprocess.run(["gh", "api", "rate_limit"], capture_output=True, text=True).stdout
                           or "{}").get("resources", {}).get("core", {}).get("reset", 0)
        delay = min(max(reset - time.time(), 0) + 5, 20 * 60) if reset else 60
    elif any(code in err for code in ("http 500", "http 502", "http 503", "http 504")):
        delay = 15
    else:
        return False
    time.sleep(delay)
    return True


def gh(path, every=True):
    pages = gh_pages(path, every=every)
    return [x for page in pages for x in page] if isinstance(pages[0], list) else pages[0]


def gone(err):
    """True when GitHub answered 404: the fork or its branch no longer exists. Any other failure is not this."""
    return "http 404" in (err.stderr or "").lower()


def authors(commits):
    """Distinct people who wrote the commits: a linked account, else the email; bots left out."""
    people = set()
    for c in commits:
        user = c.get("author") or {}
        login = user.get("login")
        if user.get("type") == "Bot" or (login or "").endswith("[bot]"):
            continue
        people.add(login or c["commit"]["author"]["email"].lower())
    return people


def measure(fork, upstream_pushed, ours):
    """Commits of another fork that neither upstream nor we have, distinct authors of them and stars, or None if
    nothing new (or the fork is gone). `ours` is the set of our own commits (own_commits): a fork that merged our main
    would otherwise be credited with our commits and our contributors. Only upstream is compared with the fork, which
    is in its network, so no compare crosses from one fork network to another (none can, once ours is detached)."""
    if fork["pushed_at"] <= upstream_pushed:
        return None
    owner, branch = fork["owner"]["login"], fork["default_branch"]
    try:
        # The compare answer pages its commits: read every page, or the
        # count stops at the first hundred commits' authors.
        pages = gh_pages(f"repos/{UPSTREAM}/compare/main...{owner}:{fork['name']}:{branch}?per_page=100")
    except subprocess.CalledProcessError as err:
        # A rate limit or a 5xx must stop the build: dropping the fork would let a false ranking publish.
        if gone(err):
            return None
        raise
    commits = [c for page in pages for c in page["commits"] if c["sha"] not in ours]
    if not commits:
        return None
    return {"name": fork["full_name"], "ahead": len(commits),
            "contributors": len(authors(commits)), "stars": fork["stargazers_count"]}


def own_commits(repo):
    """Our commits that upstream lacks: those on our main since our repository was made, less upstream's since then.
    Listed per repository, it needs no compare across fork networks, so it works for a fork and a detached one alike."""
    since = repo["created_at"]
    mine = gh_pages(f"repos/{OURS}/commits?sha={repo['default_branch']}&since={since}&per_page=100")
    theirs = gh_pages(f"repos/{UPSTREAM}/commits?since={since}&per_page=100")
    upstream = {c["sha"] for page in theirs for c in page}
    return [c for page in mine for c in page if c["sha"] not in upstream]


def measure_ours(repo, commits):
    return {"name": OURS, "ahead": len(commits), "contributors": len(authors(commits)),
            "stars": repo["stargazers_count"]}


def rank(rows):
    return sorted(rows, key=lambda r: (-r["ahead"], -r["contributors"], -r["stars"], r["name"]))


def render(rows):
    lines = [START, "<table class=\"forks\">",
             "<thead><tr><th>#</th><th>Fork</th><th>Own commits</th>"
             "<th>Contributors</th><th>Stars</th></tr></thead>", "<tbody>"]
    for i, r in enumerate(rows, 1):
        name = html.escape(r["name"])
        mine = ' class="ours"' if r["name"] == OURS else ""
        lines.append(f"<tr{mine}><td>{i}</td><td><a href=\"https://github.com/{name}\">{name}</a></td>"
                     f"<td>{r['ahead']}</td><td>{r['contributors']}</td><td>{r['stars']}</td></tr>")
    lines += ["</tbody>", "</table>", END]
    return "\n".join(lines)


def written(spec, n):
    """A count as numbers.json says to write it."""
    return FORMATS[spec["format"]](int(n))


def format_attr(spec):
    """data-format tells live-stats.js how to write a newer count; plain needs none."""
    return "" if spec["format"] == "plain" else f' data-format="{spec["format"]}"'


def render_stats(values, now):
    """Our own numbers and when they were read: one cell for each number numbers.json shows on the page."""
    lines = [STATS_START, "<dl class=\"stats\">"]
    lines += [f"<div><dt>{html.escape(spec['label'])}</dt><dd data-stat=\"{spec['key']}\"{format_attr(spec)}>"
              f"{written(spec, values[spec['key']])}</dd></div>" for spec in NUMBERS if "page" in spec["shown"]]
    day = f"{now.day} {now:%B %Y}"
    lines += ["</dl>", f"<p class=\"stats-when\">Numbers from GitHub, <span data-stats-when "
              f"data-built=\"{now:%Y-%m-%dT%H:%M:%SZ}\">as of {day}</span>.</p>", STATS_END]
    return "\n".join(lines)


def fill(page, values):
    """Every element with data-stat="KEY", wherever it stands on the page, gets KEY's number and format.

    Raises ValueError for a key numbers.json does not have, and for an element that holds more than text."""
    specs = {spec["key"]: spec for spec in NUMBERS}
    seen = 0

    def swap(m):
        nonlocal seen
        seen += 1
        spec = specs.get(m.group(3))
        if spec is None:
            raise ValueError(f'data-stat="{m.group(3)}" is not a number in tools/site-stats/numbers.json')
        return f"{m.group(1)}{format_attr(spec)}{m.group(4)}{written(spec, values[spec['key']])}{m.group(5)}"

    out = STAT.sub(swap, page)
    if seen != page.count("data-stat="):
        raise ValueError("an element with data-stat must hold text only, in one tag")
    return out


def splice(page, block, start=START, end=END):
    a, b = page.index(start), page.index(end) + len(end)
    return page[:a] + block + page[b:]


def problems(rows):
    if not rows or rows[0]["name"] != OURS:
        lead = rows[0]["name"] if rows else "nobody"
        return [f"{OURS} is not the first row ({lead} leads): the page would show the first row's numbers as ours"]
    return []


def main(argv):
    rel = argv[0] if argv else "site/index.html"
    up = gh(f"repos/{UPSTREAM}")
    forks = gh(f"repos/{UPSTREAM}/forks?per_page=100")
    repo = gh(f"repos/{OURS}")
    commits = own_commits(repo)
    shas = {c["sha"] for c in commits}
    others = [r for f in forks if f["full_name"] != OURS and (r := measure(f, up["pushed_at"], shas))]
    rows = rank([measure_ours(repo, commits)] + others)[:TOP]
    bad = problems(rows)
    for msg in bad:
        print(f"::error file={rel}::{msg}")
    if bad:
        return 1
    # First page only: the count is in it, and a search may be asked only 30 times a minute.
    merged = gh(f"search/issues?q=repo:{OURS}+is:pr+is:merged&per_page=1", every=False)
    if merged.get("incomplete_results") or not isinstance(merged.get("total_count"), int):
        print(f"::error file={rel}::GitHub gave no count of merged pull requests")
        return 1
    page = ROOT / rel
    text = splice(page.read_text(encoding="utf-8"), render(rows))
    now = datetime.now(timezone.utc)
    values = {"ahead": rows[0]["ahead"], "contributors": rows[0]["contributors"], "stars": rows[0]["stars"],
              "merged_prs": merged["total_count"], "forks": repo["forks_count"]}
    try:
        text = fill(splice(text, render_stats(values, now), STATS_START, STATS_END), values)
    except (KeyError, ValueError) as err:
        print(f"::error file={rel}::{err}")
        return 1
    page.write_text(text, encoding="utf-8")
    print(f"fork-table: {len(forks)} forks, top {len(rows)} written")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
