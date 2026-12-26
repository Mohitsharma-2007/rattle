"""site/live-stats.js shows stats.json's numbers and never anything unproved.

The script is run in node against the cells of the real page and a made-up
stats.json. A fresh file updates the numbers and the "updated N min ago"
line; the fork table is rewritten only when the file says it is whole and
its rows are in rank order. When the file and the page's build are both
more than 15 minutes old, the script asks GitHub's public API for the
numbers it can give, and a visitor GitHub refuses (no calls left for their
address) keeps what the page had, with nothing shown and no second try for
half an hour. The script reads two hosts, both GitHub's, and sends nothing
of the visitor's to either.
"""
import json
import os
import re
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"
SCRIPT = SITE / "live-stats.js"
OURS = "openrattleorg/rattle"
STATS_URL = "https://raw.githubusercontent.com/openrattleorg/stats/main/stats.json"
API = "https://api.github.com"
REPO_URL = f"{API}/repos/{OURS}"
COMPARE_URL = f"{API}/repos/anthropics/rattle/compare/main...openrattleorg:rattle:main?per_page=1&page=2"
SEARCH_URL = f"{API}/search/issues?per_page=1&q=repo%3Aopenrattleorg%2Frattle%20is%3Apr%20is%3Amerged"
PLAIN = {"credentials": "omit", "referrerPolicy": "no-referrer"}
NUMBERS = json.loads((ROOT / "tools/site-stats/numbers.json").read_text(encoding="utf-8"))["numbers"]
MIN = 60 * 1000


def ok(body):
    return {"status": 200, "body": body}


def github(stars=64, forks=20, ahead=1500, merged=700, **repo):
    """GitHub's three answers, as its public API gives them to anyone."""
    return {"repo": ok({"full_name": OURS, "stargazers_count": stars, "forks_count": forks, "default_branch": "main",
                        "parent": {"full_name": "anthropics/rattle", "default_branch": "main"}, **repo}),
            "compare": ok({"ahead_by": ahead, "behind_by": 0, "commits": []}),
            "search": ok({"total_count": merged, "incomplete_results": False, "items": []})}

# A page made of plain objects: just what the script reads and writes.
# Setting HTML on a node throws, so only text and attributes can change.
HARNESS = r"""
const live = require(process.argv.at(-1));
const job = JSON.parse(require("fs").readFileSync(0, "utf8"));
const node = (text, attrs = {}) => {
  const n = {
    textContent: text, hidden: false, className: attrs.class ?? "", attrs: { ...attrs },
    getAttribute: (k) => (k in n.attrs ? n.attrs[k] : null),
    setAttribute: (k, v) => { n.attrs[k] = String(v); },
  };
  for (const k of ["innerHTML", "outerHTML"]) {
    Object.defineProperty(n, k, { set() { throw new Error("HTML written"); } });
  }
  return n;
};
const heads = job.heads.map((h) => node(h));
const rows = job.rows.map((r) => {
  const tr = node("", { class: r.ours ? "ours" : "" });
  tr.cells = r.cells.map((c) => node(c));
  tr.link = node(r.cells[1], { href: "https://github.com/" + r.cells[1] });
  // the link is the Fork cell's text
  Object.defineProperty(tr.cells[1], "textContent", { get: () => tr.link.textContent, set() { throw new Error("cell overwritten"); } });
  tr.querySelector = (q) => (q === "a" ? tr.link : null);
  tr.querySelectorAll = (q) => (q === "td" ? tr.cells : []);
  return tr;
});
const table = { querySelectorAll: (q) => (q === "thead th" ? heads : q === "tbody tr" ? rows : []) };
const stats = Object.entries(job.stats).map(([k, v]) => node(v, { "data-stat": k, ...(job.formats?.[k] ? { "data-format": job.formats[k] } : {}) }));
// the same number shown a second time, somewhere else on the page
for (const [k, v] of Object.entries(job.elsewhere ?? {})) stats.push(node(v, { "data-stat": k, "data-place": "elsewhere" }));
const when = node(job.when, { "data-built": job.built });
const claims = job.claims.map((c) => node(c.text, { "data-unless-first": c.unless }));
const doc = {
  visibilityState: "visible",
  querySelector: (q) => (q === "table.forks" ? (job.no_table ? null : table) : q === "[data-stats-when]" ? (job.no_when ? null : when) : null),
  querySelectorAll: (q) => (q === "[data-stat]" ? stats : q === "[data-unless-first]" ? claims : []),
};
const asked = [];
// The file's answers come in turn. GitHub's API answers what job.api says for
// each of its three addresses, and refuses (403, no calls left) any other.
const kind = (url) => (url === live.API + "/repos/openrattleorg/rattle" ? "repo" : url.startsWith(live.API + "/repos/") && url.includes("/compare/") ? "compare"
  : url.startsWith(live.API + "/search/issues?") ? "search" : "other");
const files = () => asked.filter((a) => a.url === live.FILE).length;
const get = async (url, opts) => {
  asked.push({ url, opts });
  let a;
  if (url === live.FILE) a = job.answers[Math.min(files(), job.answers.length) - 1];
  else {
    const said = (job.api ?? {})[kind(url)] ?? { status: 403, body: { message: "API rate limit exceeded for 203.0.113.9." } };
    a = Array.isArray(said) ? said[Math.min(asked.filter((x) => kind(x.url) === kind(url)).length, said.length) - 1] : said;
  }
  if (a.throws) throw new Error("no network");
  return { ok: a.status === 200, status: a.status, json: async () => (typeof a.body === "string" ? JSON.parse(a.body) : a.body) };
};
const snap = () => ({
  rows: rows.map((r) => ({ cells: r.cells.map((c) => c.textContent), hidden: r.hidden, ours: r.className === "ours", href: r.link.getAttribute("href") })),
  stats: Object.fromEntries(stats.filter((s) => !s.getAttribute("data-place")).map((s) => [s.getAttribute("data-stat"), s.textContent])),
  elsewhere: Object.fromEntries(stats.filter((s) => s.getAttribute("data-place")).map((s) => [s.getAttribute("data-stat"), s.textContent])),
  when: when.textContent,
  claims: claims.map((c) => c.textContent),
});
(async () => {
  let now = job.now;
  const steps = [];
  if (job.clock) {
    // the browser loop: a tick at each time given, as the timer would call it
    let tick;
    live.start(doc, get, () => now, (f) => { tick = f; });
    await new Promise((r) => setTimeout(r, 5));
    steps.push({ now, asked: files(), api: asked.length - files(), ...snap() });
    for (const step of job.clock) {
      now = step.now;
      doc.visibilityState = step.hidden ? "hidden" : "visible";
      await tick();
      steps.push({ now, asked: files(), api: asked.length - files(), ...snap() });
    }
  } else {
    steps.push({ at: await live.load(doc, get, () => now) });
  }
  console.log(JSON.stringify({ asked, url: live.FILE, steps, ...snap() }));
})();
"""


def page_parts():
    """The cells the script works on, cut from the real page."""
    page = (SITE / "index.html").read_text(encoding="utf-8")
    table = page[page.index("<!-- forks:start -->"):page.index("<!-- forks:end -->")]
    heads = re.findall(r"<th>([^<]*)</th>", table)
    rows = [{"ours": 'class="ours"' in attrs, "cells": [re.sub(r"<[^>]+>", "", td) for td in re.findall(r"<td>(.*?)</td>", body)]}
            for attrs, body in re.findall(r"<tr([^>]*)>(<td>.*?)</tr>", table)]
    block = page[page.index("<!-- stats:start -->"):page.index("<!-- stats:end -->")]
    stats = dict(re.findall(r'<dd data-stat="([a-z_]+)">(\d+)</dd>', block))
    built, when = re.search(r'<span data-stats-when data-built="([^"]+)">([^<]*)</span>', block).groups()
    claims = [{"unless": u, "text": t} for u, t in re.findall(r'<[a-z0-9]+ data-unless-first="([^"]+)">([^<]*)<', page)]
    return {"heads": heads, "rows": rows, "stats": stats, "built": built, "when": when, "claims": claims}


def stamp(ms):
    import datetime
    return datetime.datetime.fromtimestamp(ms / 1000, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def ms(text):
    import datetime
    return int(datetime.datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=datetime.timezone.utc).timestamp() * 1000)


def row(name, ahead, contributors=1, stars=0):
    return {"name": name, "ahead": ahead, "contributors": contributors, "stars": stars}


# Skipped only on a machine without node; CI has it and must run these.
@unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
class LiveStats(unittest.TestCase):
    def setUp(self):
        self.page = page_parts()
        self.assertEqual(self.page["heads"], ["#", "Fork", "Own commits", "Contributors", "Stars"])
        self.assertEqual(self.page["rows"][0]["cells"][1], OURS)
        self.assertEqual(set(self.page["stats"]), {n["key"] for n in NUMBERS if "page" in n["shown"]})
        self.assertGreaterEqual(len(self.page["claims"]), 2)
        self.built = ms(self.page["built"])
        self.now = self.built + 7 * 24 * 60 * MIN  # a visit a week after the build

    def doc(self, age_min=3, rows=None, complete=True, **repo):
        """A stats.json as tools/site-stats writes it, checked `age_min` minutes before the visit."""
        mine = {"name": OURS, "stars": 31, "forks": 18, "ahead": 1100, "contributors": 25, "merged_prs": 470, **repo}
        if rows is None:
            rows = [row(OURS, mine["ahead"], mine["contributors"], mine["stars"]), row("xymoxy/rattle", 50, 3, 6),
                    row("wcygan/rattle", 34)]
        return {"version": 1, "updated": stamp(self.now - MIN), "as_of": stamp(self.now - age_min * MIN),
                "repo": mine, "forks": {"complete": complete, "rows": rows}, "state": {"turn": 1}}

    def play(self, body=None, status=200, throws=False, answers=None, **more):
        if answers is None:
            answers = [{"status": status, "throws": throws, "body": body if isinstance(body, str) else json.dumps(body)}]
        job = {**self.page, "now": self.now, "answers": answers, **more}
        run = subprocess.run(["node", "-e", HARNESS, str(SCRIPT)], input=json.dumps(job),
                             capture_output=True, text=True, timeout=60)
        self.assertEqual(run.returncode, 0, run.stderr)
        return json.loads(run.stdout)

    def built_page(self):
        return {"rows": [{"cells": r["cells"], "hidden": False, "ours": r["ours"], "href": "https://github.com/" + r["cells"][1]}
                         for r in self.page["rows"]],
                "stats": self.page["stats"], "when": self.page["when"], "claims": [c["text"] for c in self.page["claims"]]}

    def unchanged(self, got):
        self.assertEqual({k: got[k] for k in ("rows", "stats", "when", "claims")}, self.built_page())

    def test_a_fresh_file_updates_the_numbers_the_table_and_the_date(self):
        got = self.play(self.doc())
        self.assertEqual(got["stats"], {"ahead": "1100", "contributors": "25", "merged_prs": "470", "stars": "31"})
        self.assertEqual(got["when"], "updated 3 min ago")
        self.assertEqual([r["cells"] for r in got["rows"][:3]],
                         [["1", OURS, "1100", "25", "31"], ["2", "xymoxy/rattle", "50", "3", "6"], ["3", "wcygan/rattle", "34", "1", "0"]])
        self.assertEqual([r["href"] for r in got["rows"][:3]],
                         [f"https://github.com/{n}" for n in (OURS, "xymoxy/rattle", "wcygan/rattle")])
        self.assertEqual([r["ours"] for r in got["rows"][:3]], [True, False, False])
        # the file has three forks: the page's other rows are hidden, not left with old numbers
        self.assertEqual([r["hidden"] for r in got["rows"]], [False] * 3 + [True] * (len(got["rows"]) - 3))
        self.assertEqual(got["claims"], [c["text"] for c in self.page["claims"]])  # we lead: the claim stands

    def test_a_fresh_file_is_all_it_reads_and_it_sends_nothing(self):
        for age in (0, 3, 15):
            got = self.play(self.doc(age_min=age), api=github())
            self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL])  # GitHub's API is not asked
            self.assertEqual(got["stats"]["stars"], "31")
        self.assertEqual(got["url"], STATS_URL)
        self.assertEqual(got["asked"][0]["opts"], PLAIN)

    def test_a_page_just_built_asks_github_nothing_either(self):
        self.now = self.built + 10 * MIN
        got = self.play(status=404, body="Not Found", api=github())
        self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL])
        self.unchanged(got)

    def old(self, hours=3, **repo):
        """The file as a late stats job leaves it: good, newer than the page, and hours old."""
        return self.doc(age_min=hours * 60, **repo)

    def test_when_the_file_is_old_github_itself_gives_the_numbers(self):
        got = self.play(self.old(), api=github())
        # stars, commits ahead and merged pull requests are GitHub's own, read just now; contributors are the file's
        self.assertEqual(got["stats"], {"ahead": "1500", "contributors": "25", "merged_prs": "700", "stars": "64"})
        self.assertEqual(got["when"], "updated just now")
        # the table is the file's, and our own row follows our newer numbers
        self.assertEqual([r["cells"] for r in got["rows"][:3]],
                         [["1", OURS, "1500", "25", "64"], ["2", "xymoxy/rattle", "50", "3", "6"], ["3", "wcygan/rattle", "34", "1", "0"]])
        self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL, REPO_URL, COMPARE_URL, SEARCH_URL])
        for a in got["asked"]:
            self.assertEqual(a["opts"], PLAIN, a["url"])  # no header of ours, nothing of the visitor's

    def test_with_no_file_at_all_github_still_brings_the_built_page_up_to_date(self):
        for case in (dict(status=404, body="Not Found"), dict(throws=True, body="{}"), dict(body=self.old(hours=24 * 30))):
            with self.subTest(case=case):
                got = self.play(**case, api=github())
                built = self.built_page()
                self.assertEqual(got["stats"], {**built["stats"], "ahead": "1500", "merged_prs": "700", "stars": "64"})
                self.assertEqual(got["when"], "updated just now")
                self.assertEqual(got["rows"][0]["cells"], ["1", OURS, "1500", built["rows"][0]["cells"][3], "64"])
                self.assertEqual(got["rows"][1:], built["rows"][1:])

    def test_a_visitor_with_no_calls_left_keeps_what_the_page_had_and_sees_no_error(self):
        refusals = ({"status": 403, "body": {"message": "API rate limit exceeded for 203.0.113.9."}},
                    {"status": 429, "body": {"message": "You have exceeded a secondary rate limit."}},
                    {"status": 500, "body": "<html>"}, {"status": 200, "body": "not json"}, {"status": 200, "body": "[]"},
                    {"status": 200, "body": "null"}, {"throws": True, "body": "{}"})
        for refusal in refusals:
            with self.subTest(refusal=refusal):
                api = {"repo": refusal, "compare": refusal, "search": refusal}
                got = self.play(self.old(), api=api)
                # the file's numbers, with their true age
                self.assertEqual(got["stats"], {"ahead": "1100", "contributors": "25", "merged_prs": "470", "stars": "31"})
                self.assertEqual(got["when"], "updated 3 h ago")
                self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL, REPO_URL])  # one call, then it stops
                self.unchanged(self.play(status=404, body="Not Found", api=api))  # and with no file: the built page

    def test_a_refused_tab_does_not_ask_github_again_for_half_an_hour(self):
        answers = [{"status": 200, "body": json.dumps(self.old())}]
        clock = [{"now": self.now + m * MIN} for m in (5, 10, 15, 20, 25, 30, 35)]
        steps = self.play(answers=answers, clock=clock)["steps"]  # GitHub refuses every call
        self.assertEqual([s["asked"] for s in steps], [1, 2, 3, 4, 5, 6, 7, 8])
        self.assertEqual([s["api"] for s in steps], [1, 1, 1, 1, 1, 1, 2, 2])
        self.assertEqual({s["stats"]["stars"] for s in steps}, {"31"})
        self.assertEqual(steps[-1]["when"], "updated 3 h ago")

    def test_an_open_tab_keeps_githubs_numbers_and_asks_again_only_when_they_are_old(self):
        first, second = github(stars=64), github(stars=66)
        api = {k: [first[k], second[k]] for k in first}
        answers = [{"status": 200, "body": json.dumps(self.old())}]
        clock = [{"now": self.now + m * MIN} for m in (5, 10, 15, 20)]
        steps = self.play(answers=answers, clock=clock, api=api)["steps"]
        self.assertEqual([s["api"] for s in steps], [3, 3, 3, 3, 6])
        # the old file, read again every five minutes, never takes the newer numbers back
        self.assertEqual([s["stats"]["stars"] for s in steps], ["64", "64", "64", "64", "66"])
        self.assertEqual([s["when"] for s in steps],
                         ["updated just now", "updated 5 min ago", "updated 10 min ago", "updated 15 min ago", "updated just now"])

    def test_a_newer_file_takes_over_from_githubs_numbers(self):
        later = self.doc(age_min=0, stars=70)
        later["as_of"] = stamp(self.now + 4 * MIN)
        later["forks"]["rows"][0]["stars"] = 70
        answers = [{"status": 200, "body": json.dumps(self.old())}, {"status": 200, "body": json.dumps(later)}]
        steps = self.play(answers=answers, clock=[{"now": self.now + 5 * MIN}], api=github())["steps"]
        self.assertEqual([s["stats"]["stars"] for s in steps], ["64", "70"])
        self.assertEqual([s["stats"]["contributors"] for s in steps], ["25", "25"])
        self.assertEqual([s["api"] for s in steps], [3, 3])
        self.assertEqual(steps[-1]["when"], "updated 1 min ago")

    def test_one_failed_answer_leaves_only_its_own_number_as_it_was(self):
        busy = {"status": 503, "body": "busy"}
        got = self.play(self.old(), api={**github(), "compare": busy})
        self.assertEqual(got["stats"], {"ahead": "1100", "contributors": "25", "merged_prs": "700", "stars": "64"})
        got = self.play(self.old(), api={**github(), "search": ok({"total_count": 3, "incomplete_results": True})})
        self.assertEqual(got["stats"], {"ahead": "1500", "contributors": "25", "merged_prs": "470", "stars": "64"})
        # a repository with no parent named: nothing to compare against, so no compare call
        got = self.play(self.old(), api=github(parent=None))
        self.assertEqual(got["stats"]["ahead"], "1100")
        self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL, REPO_URL, SEARCH_URL])

    def test_an_answer_from_github_in_another_shape_is_not_shown(self):
        for change in (dict(full_name="someone/else"), dict(stargazers_count="64"), dict(stargazers_count=-1),
                       dict(stargazers_count=None), dict(forks_count=1.5), dict(stargazers_count="<img src=x onerror=alert(1)>")):
            with self.subTest(change=change):
                got = self.play(self.old(), api=github(**change))
                self.assertEqual(got["stats"], {"ahead": "1100", "contributors": "25", "merged_prs": "470", "stars": "31"})
                self.assertEqual(got["when"], "updated 3 h ago")
        for parent in ({"full_name": "a/b/../c", "default_branch": "main"}, {"full_name": "anthropics/rattle", "default_branch": "x?y=1"},
                       {"full_name": "anthropics/rattle", "default_branch": "a..b"}, "anthropics/rattle"):
            with self.subTest(parent=parent):
                got = self.play(self.old(), api=github(parent=parent))
                self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL, REPO_URL, SEARCH_URL])  # never a made-up address
        got = self.play(self.old(), api={**github(), "compare": ok({"ahead_by": "1500"})})
        self.assertEqual(got["stats"]["ahead"], "1100")

    def test_githubs_number_never_makes_the_table_lie(self):
        behind = int(self.page["rows"][1]["cells"][2]) - 1
        got = self.play(status=404, body="Not Found", api=github(ahead=behind))
        self.assertEqual(got["stats"]["ahead"], str(behind))
        self.assertEqual(got["rows"], self.built_page()["rows"])

    def test_every_place_that_shows_a_number_follows_it_in_its_own_format(self):
        elsewhere = {"stars": "0", "forks": "0", "ahead": "0"}
        got = self.play(self.doc(), elsewhere=elsewhere, formats={"ahead": "grouped", "stars": "roman"})
        self.assertEqual(got["elsewhere"], {"stars": "31", "forks": "18", "ahead": "1100"})
        self.assertEqual(got["stats"]["ahead"], "1,100")
        self.assertEqual(got["stats"]["stars"], self.page["stats"]["stars"])  # a format nobody defined: left as built
        got = self.play(self.old(), api=github(ahead=1234567), elsewhere=elsewhere, formats={"ahead": "grouped"})
        self.assertEqual((got["stats"]["ahead"], got["elsewhere"]), ("1,234,567", {"stars": "64", "forks": "20", "ahead": "1234567"}))
        # a number the page does not know (the job may add one before the page shows it) changes nothing
        self.assertEqual(self.play(self.doc(downloads=5))["stats"]["stars"], "31")

    def test_the_age_line_is_the_files_own_date(self):
        for age, text in ((0, "updated just now"), (1, "updated 1 min ago"), (59, "updated 59 min ago"), (60, "updated 1 h ago"),
                          (5 * 60 + 20, "updated 5 h ago"), (47 * 60, "updated 47 h ago"), (3 * 24 * 60, "updated 3 days ago")):
            with self.subTest(age=age):
                got = self.play(self.doc(age_min=age))
                self.assertEqual(got["when"], text)
                self.assertEqual(got["stats"]["ahead"], "1100")
        # a visitor whose clock is a little slow still gets the file; "just now" is the most it says
        self.assertEqual(self.play(self.doc(age_min=-2))["when"], "updated just now")

    def test_a_file_older_than_the_page_changes_nothing(self):
        stale = self.doc()
        stale["as_of"] = stamp(self.built - MIN)
        stale["updated"] = stale["as_of"]
        self.unchanged(self.play(stale))

    def test_a_file_dated_in_the_future_changes_nothing(self):
        self.unchanged(self.play(self.doc(age_min=-30)))

    def test_a_missing_or_failed_file_changes_nothing(self):
        for case in (dict(status=404, body="Not Found"), dict(status=403, body="{}"), dict(status=500, body="<html>"),
                     dict(status=200, body="not json"), dict(status=200, body=""), dict(status=200, body="null"),
                     dict(status=200, body="[]"), dict(status=200, body='"x"'), dict(throws=True, body="{}")):
            with self.subTest(case=case):
                got = self.play(**case)
                self.unchanged(got)
                # it asks GitHub once, is refused here, and stops
                self.assertEqual([a["url"] for a in got["asked"]], [STATS_URL, REPO_URL])

    def test_a_file_in_another_shape_changes_nothing(self):
        bad = []
        for change in (dict(version=2), dict(repo=None), dict(repo=[]), dict(as_of=None), dict(as_of="yesterday"),
                       dict(as_of=1797765593), dict(as_of="2026-12-20 12:00:00")):
            bad.append({**self.doc(), **change})
        for key in ("stars", "forks", "ahead", "contributors", "merged_prs"):
            for value in ("24", "<img src=x onerror=alert(1)>", -1, 1.5, 1e21, None, True, [3], {"n": 3}):
                bad.append(self.doc(**{key: value}))
        bad.append(self.doc(name="someone/else"))
        for doc in bad:
            with self.subTest(doc=doc):
                self.unchanged(self.play(doc))

    def test_rows_are_never_reordered_unless_the_file_proves_the_order(self):
        mine = row(OURS, 1100, 25, 31)
        second = self.page["rows"][1]["cells"]
        cases = {
            "not whole yet": dict(complete=False),
            "out of order": dict(rows=[mine, row("wcygan/rattle", 34), row("xymoxy/rattle", 50, 3, 6)]),
            "a tie in the wrong order": dict(rows=[mine, row("b/x", 5), row("a/x", 5)]),
            "a fork twice": dict(rows=[mine, row("b/x", 5), row("b/x", 5)]),
            "our row disagrees with our numbers": dict(rows=[row(OURS, 1099, 25, 31), row("b/x", 5)]),
            "we are not in it": dict(rows=[row("b/x", 5000)]),
            "no rows": dict(rows=[]),
            "too many rows": dict(rows=[mine] + [row(f"u{i}/x", 100 - i) for i in range(10)]),
            "a name that is not a repository": dict(rows=[mine, row("<img src=x onerror=alert(1)>", 5)]),
            "a name with a path in it": dict(rows=[mine, row("evil.example/x/../y", 5)]),
            "a count that is not a number": dict(rows=[mine, row("b/x", "5")]),
            "nothing ahead": dict(rows=[mine, row("b/x", 0)]),
            "rows not a list": dict(rows={"0": mine}),
        }
        for why, change in cases.items():
            with self.subTest(why=why):
                got = self.play(self.doc(**change))
                # our numbers are good, so the status line and our own row follow them...
                self.assertEqual(got["stats"]["ahead"], "1100")
                self.assertEqual(got["rows"][0]["cells"], ["1", OURS, "1100", "25", "31"])
                # ...and every other row stays as built, in place
                self.assertEqual(got["rows"][1:], self.built_page()["rows"][1:])
                self.assertEqual(got["rows"][1]["cells"], second)
                self.assertEqual(got["claims"], [c["text"] for c in self.page["claims"]])

    def test_our_own_row_is_left_alone_if_it_would_no_longer_sort_first(self):
        behind = int(self.page["rows"][1]["cells"][2]) - 1
        got = self.play(self.doc(complete=False, ahead=behind))
        self.assertEqual(got["stats"]["ahead"], str(behind))  # the number is true and shown
        self.assertEqual(got["rows"], self.built_page()["rows"])  # but the built table is not made to lie

    def test_when_another_fork_leads_the_page_stops_saying_we_do(self):
        rows = [row("new/rattle", 2000, 4, 9), row(OURS, 1100, 25, 31), row("xymoxy/rattle", 50, 3, 6)]
        got = self.play(self.doc(rows=rows))
        self.assertEqual([r["cells"][:2] for r in got["rows"][:2]], [["1", "new/rattle"], ["2", OURS]])
        self.assertEqual([r["ours"] for r in got["rows"][:2]], [False, True])
        self.assertEqual(got["claims"], [c["unless"] for c in self.page["claims"]])
        for text in got["claims"]:
            self.assertNotIn("most", text)

    def test_the_first_place_wording_comes_back_when_we_lead_again(self):
        leads = self.doc(rows=[row("new/rattle", 2000, 4, 9), row(OURS, 1100, 25, 31), row("xymoxy/rattle", 50, 3, 6)])
        ours = self.doc()
        answers = [{"status": 200, "body": json.dumps(leads)}, {"status": 200, "body": json.dumps(ours)}]
        steps = self.play(answers=answers, clock=[{"now": self.now + 5 * MIN}])["steps"]
        self.assertEqual(steps[0]["claims"], [c["unless"] for c in self.page["claims"]])  # another fork leads
        self.assertEqual(steps[1]["claims"], [c["text"] for c in self.page["claims"]])  # and we lead again

    def test_a_page_without_the_status_line_or_table_is_left_alone(self):
        got = self.play(self.doc(), no_when=True)
        self.assertEqual((got["stats"], got["rows"]), (self.built_page()["stats"], self.built_page()["rows"]))
        got = self.play(self.doc(), no_table=True)
        self.assertEqual(got["stats"]["stars"], "31")
        self.assertEqual(got["rows"], self.built_page()["rows"])

    def test_an_open_tab_keeps_the_age_true_and_reads_again_every_five_minutes(self):
        first, later = self.doc(age_min=2), self.doc(age_min=2, stars=40)
        later["as_of"] = stamp(self.now + 4 * MIN)
        later["forks"]["rows"][0]["stars"] = 40
        answers = [{"status": 200, "body": json.dumps(first)}, {"status": 503, "body": "busy"}, {"status": 200, "body": json.dumps(later)}]
        clock = [{"now": self.now + 1 * MIN}, {"now": self.now + 4 * MIN},
                 {"now": self.now + 5 * MIN, "hidden": True},   # not in view: no request
                 {"now": self.now + 6 * MIN},                    # asks; GitHub's numbers could not be read: keeps the last
                 {"now": self.now + 10 * MIN}, {"now": self.now + 11 * MIN}]
        steps = self.play(answers=answers, clock=clock)["steps"]
        self.assertEqual([s["asked"] for s in steps], [1, 1, 1, 1, 2, 2, 3])
        self.assertEqual([s["api"] for s in steps], [0, 0, 0, 0, 1, 1, 1])  # asked once, when the file could not be read
        self.assertEqual([s["when"] for s in steps],
                         ["updated 2 min ago", "updated 3 min ago", "updated 6 min ago", "updated 7 min ago",
                          "updated 8 min ago", "updated 12 min ago", "updated 7 min ago"])
        self.assertEqual([s["stats"]["stars"] for s in steps], ["31"] * 6 + ["40"])


class Page(unittest.TestCase):
    def test_script_writes_text_only_and_knows_two_addresses(self):
        text = SCRIPT.read_text(encoding="utf-8")
        for word in ("innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "Function(",
                     "createElement", "localStorage", "sessionStorage", "cookie", "Authorization", "headers", "method:"):
            self.assertNotIn(word, text)
        # the stats file, GitHub's public API, and the prefix of the links it writes into the table
        self.assertEqual(sorted(set(re.findall(r"https?://[^\s\"'`]+", text))), [API, "https://github.com/${r.name}", STATS_URL])
        # two requests in the code, each to one of those and each sent bare
        self.assertEqual(re.findall(r"\bget\(([^)]*)\)", text), ["API + path, PLAIN", "FILE, PLAIN"])
        self.assertIn('const PLAIN = { credentials: "omit", referrerPolicy: "no-referrer" };', text)

    @unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
    def test_the_page_the_script_and_the_build_agree_with_the_one_list_of_numbers(self):
        import fork_table as ft
        show = ("const l = require(process.argv.at(-1)); const ns = [0, 7, 999, 1000, 1436, 1234567];"
                "console.log(JSON.stringify({ live: Object.fromEntries(Object.entries(l.LIVE).map(([k, v]) => [k, v[0]])),"
                " ask: Object.keys(l.ASK), formats: Object.fromEntries(Object.entries(l.FORMATS).map(([k, f]) => [k, ns.map(f)])) }))")
        run = subprocess.run(["node", "-e", show, str(SCRIPT)], capture_output=True, text=True, timeout=60)
        self.assertEqual(run.returncode, 0, run.stderr)
        js = json.loads(run.stdout)
        # each number GitHub can give a browser is read the way the list says, and no other
        self.assertEqual(js["live"], {n["key"]: n["live"] for n in NUMBERS if n["live"]})
        self.assertLessEqual(set(js["live"].values()), set(js["ask"]))
        # the browser and the build write a count the same way
        self.assertEqual(js["formats"], {k: [f(n) for n in (0, 7, 999, 1000, 1436, 1234567)] for k, f in ft.FORMATS.items()})
        # every place on the page shows a number from the list, in the list's format
        page = (SITE / "index.html").read_text(encoding="utf-8")
        specs = {n["key"]: n for n in NUMBERS}
        places = re.findall(r'data-stat="([^"]*)"(?: data-format="([^"]*)")?', page)
        self.assertGreaterEqual(len(places), 4)
        for key, how in places:
            self.assertIn(key, specs)
            self.assertEqual(how or "plain", specs[key]["format"], key)
        self.assertEqual(len(places), page.count('data-stat="'))

    def test_page_loads_scripts_from_our_own_origin_with_none_inline(self):
        page = (SITE / "index.html").read_text(encoding="utf-8")
        self.assertRegex(page, r'<script src="/live-stats\.js\?v=[0-9a-f]{10}" defer></script>')
        for tag, body in re.findall(r"<script\b([^>]*)>(.*?)</script>", page, re.S):
            if "application/ld+json" in tag:
                continue  # data, not code
            self.assertRegex(tag, r'\bsrc="/[^/"][^"]*"')
            self.assertEqual(body.strip(), "")
        self.assertNotRegex(page, r"\son[a-z]+=\"")  # no inline handlers either
        self.assertNotIn("api.github.com", page)

    def test_headers_let_scripts_reach_the_stats_file_and_githubs_api_and_nothing_else(self):
        text = (SITE / "_headers").read_text(encoding="utf-8")
        policies = re.findall(r"^\s*Content-Security-Policy:\s*(.*)$", text, re.M)
        self.assertEqual(policies, [
            "default-src 'self'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self' data:; "
            "connect-src 'self' https://raw.githubusercontent.com https://api.github.com; frame-ancestors 'none'; base-uri 'self'; "
            "form-action 'none'; object-src 'none'"])
        # GitHub's API may be read by a script (connect-src) and is named nowhere else in the policy
        self.assertEqual(policies[0].count("github"), 2)

    def test_the_fonts_are_our_own_files(self):
        page = (SITE / "index.html").read_text(encoding="utf-8")
        style = (SITE / "style.css").read_text(encoding="utf-8")
        for text in (page, style):
            self.assertNotRegex(text, r"fonts\.(googleapis|gstatic)\.com")
        used = set(re.findall(r'"?/fonts/([a-z0-9-]+\.woff2)"?', page + style))
        self.assertEqual(used, {f.name for f in (SITE / "fonts").glob("*.woff2")})
        for name in used:
            self.assertEqual((SITE / "fonts" / name).read_bytes()[:4], b"wOF2", name)
        # the licence asks that its text travel with the fonts
        self.assertEqual(len(list((SITE / "fonts").glob("OFL-*.txt"))), 3)

    def test_no_visitor_path_runs_a_worker(self):
        # A functions/ folder or a _worker.js would run on page views and spend the shared free quota.
        self.assertFalse((ROOT / "functions").exists())
        self.assertFalse((SITE / "functions").exists())
        self.assertFalse((SITE / "_worker.js").exists())
        self.assertFalse((SITE / "_routes.json").exists())

    def test_the_mac_refresh_job_is_gone_and_nothing_points_at_it(self):
        self.assertFalse((ROOT / "tools/maintainer/refresh-site-daily.sh").exists())
        self.assertFalse((ROOT / "tools/maintainer/org.openrattle.refresh-site.plist").exists())
        for rel in ("AGENTS.md", ".github/workflows/pages.yml", "tools/maintainer/deploy-site.sh", "tools/maintainer/land-pr.sh",
                    "site/_headers", "tools/site-stats/README.md", "tools/site-stats/publish.sh"):
            self.assertNotIn("refresh-site", (ROOT / rel).read_text(encoding="utf-8"), rel)


if __name__ == "__main__":
    unittest.main()
