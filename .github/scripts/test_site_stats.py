"""tools/site-stats builds stats.json from GitHub and never writes a bad one.

It also writes README.md of openrattleorg/stats, the same numbers as a text
table, and draws the fork table that rattle's own README shows. The
workflow of openrattleorg/stats runs it through one script, publish.sh.

The job's logic (src/stats.js) is run in node against a made-up GitHub:
a small world of forks the test describes, with failures switched on where
a test wants them. A run that meets any GitHub failure writes nothing, so
the last good file stays; a run that succeeds writes a file that passes
its own check, within GitHub's hourly call limits.
"""
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[2]
JOB = ROOT / "tools/site-stats"
OURS, UPSTREAM = "openrattleorg/rattle", "anthropics/rattle"
T0 = "2026-12-20T12:00:00Z"

# A made-up GitHub, and a made-up stored file: the file is replaced only by a good run.
HARNESS = r"""
const job = JSON.parse(require("fs").readFileSync(0, "utf8"));
const w = job.world;
const answer = (status, body) => ({
  status, ok: status === 200, body: { cancel: async () => {} },
  json: async () => JSON.parse(typeof body === "string" ? body : JSON.stringify(body)),
});
const repo = (f) => ({
  full_name: f.name, fork: true, stargazers_count: f.stars, forks_count: f.forks ?? 0,
  pushed_at: f.pushed_at, created_at: "2026-12-01T00:00:00Z", default_branch: f.branch ?? "main",
});
const github = (path, run) => {
  for (const f of job.fail ?? []) {
    if (path.includes(f.on) && run >= (f.from ?? 0) && run <= (f.to ?? 1e9)) {
      if (f.throws) throw new Error("no network");
      return answer(f.status, f.body ?? { message: "API rate limit exceeded for 203.0.113.9." });
    }
  }
  const forks = w.forks.filter((f) => !f.gone);
  const find = (name) => forks.find((f) => f.name === name);
  let m;
  if (path === `/repos/${w.ours.name}`) {
    return answer(200, { ...repo(w.ours), parent: { full_name: w.upstream.name, pushed_at: w.upstream.pushed_at, default_branch: "main" } });
  }
  if ((m = path.match(/^\/repos\/([^/]+\/[^/]+)\/contributors\?per_page=100&anon=1&page=(\d+)$/))) {
    const own = m[1] === w.upstream.name ? [] : m[1] === w.ours.name ? w.ours.people : find(m[1])?.people;
    if (!own) return answer(404, { message: "Not Found" });
    const all = [...w.upstream.people, ...own];
    return answer(200, all.slice((m[2] - 1) * 100, m[2] * 100));
  }
  if ((m = path.match(/^\/repos\/([^/]+\/[^/]+)\/compare\/main\.\.\.([^:]+):([^:]+):([^?]+)\?per_page=100&page=(\d+)$/))) {
    // another fork against our main: its own commits, written by its own people in turn
    if (m[1] !== w.ours.name) return answer(500, "measured against " + m[1]);
    const f = find(`${m[2]}/${m[3]}`);
    if (!f || (f.branch ?? "main") !== m[4]) return answer(404, { message: "Not Found" });
    const all = Array.from({ length: f.ahead }, (_, i) => {
      const p = f.people[i % f.people.length];
      return p.login ? { author: { login: p.login, type: p.type }, commit: { author: { name: p.login, email: "x@y" } } }
        : { author: null, commit: { author: { name: p.name, email: p.email } } };
    });
    return answer(200, { ahead_by: f.ahead, behind_by: 0, total_commits: f.ahead, commits: all.slice((m[5] - 1) * 100, m[5] * 100) });
  }
  if ((m = path.match(/^\/repos\/([^/]+\/[^/]+)\/compare\/main\.\.\.([^:]+):([^:]+):([^?]+)\?per_page=1&page=2$/))) {
    if (m[1] !== w.upstream.name || `${m[2]}/${m[3]}` !== w.ours.name) return answer(500, "ours measured against " + m[1]);
    const f = w.ours;
    if ((f.branch ?? "main") !== m[4]) return answer(404, { message: "Not Found" });
    return answer(200, { ahead_by: f.ahead, behind_by: 0, total_commits: f.ahead, commits: [] });
  }
  if ((m = path.match(/^\/repos\/[^/]+\/[^/]+\/forks\?sort=oldest&per_page=(\d+)&page=(\d+)$/))) {
    const all = [w.ours, ...forks].map(repo);
    return answer(200, all.slice((m[2] - 1) * m[1], m[2] * m[1]));
  }
  if (path.startsWith("/search/issues?")) {
    return answer(200, { total_count: w.merged, incomplete_results: false, items: [] });
  }
  if ((m = path.match(/^\/repos\/([^/]+\/[^/?]+)$/))) {
    const f = find(m[1]);
    return f ? answer(200, repo(f)) : answer(404, { message: "Not Found" });
  }
  return answer(500, "unknown path " + path);
};
(async () => {
  const { run, valid, LIMITS } = await import(process.argv.at(-1));
  let stored = job.stored ?? null;
  const runs = [];
  for (let i = 0; i < job.runs; i += 1) {
    for (const change of job.changes ?? []) {
      if (change.at !== i) continue;
      const f = change.name === w.ours.name ? w.ours : w.forks.find((x) => x.name === change.name);
      Object.assign(f, change.set);
    }
    const asked = [];
    const fetch = async (url, init) => {
      asked.push({ url, auth: init.headers.Authorization ?? null });
      if (!url.startsWith("https://api.github.com/")) throw new Error("left GitHub: " + url);
      return github(url.slice("https://api.github.com".length), i);
    };
    const now = new Date(Date.parse(job.now) + i * 300000);
    const got = await run({ fetch, token: job.token ?? "", previous: stored, now });
    if (got.ok) stored = JSON.parse(JSON.stringify(got.doc));
    runs.push({ ok: got.ok, reason: got.reason ?? null, calls: got.calls, asked, valid: got.ok ? valid(got.doc) : null,
      wrote: got.ok ? got.doc : null });
  }
  console.log(JSON.stringify({ runs, stored, limits: LIMITS, valid_stored: valid(stored) }));
})();
"""


def person(login):
    return {"login": login, "type": "User", "contributions": 1}


def fork(name, ahead, people=("a",), stars=0, pushed="2026-12-19T00:00:00Z", **more):
    """A fork that pushed after upstream's last push, with `ahead` commits of its own."""
    return {"name": name, "ahead": ahead, "stars": stars, "pushed_at": pushed,
            "people": [person(p) for p in people], **more}


def world(forks=(), **ours):
    mine = {"name": OURS, "ahead": 1028, "stars": 24, "forks": 17, "pushed_at": "2026-12-20T10:57:49Z",
            "people": [person(f"p{i}") for i in range(22)] + [{"login": "github-actions[bot]", "type": "Bot"}], **ours}
    return {"ours": mine, "merged": 433, "forks": list(forks),
            "upstream": {"name": UPSTREAM, "pushed_at": "2026-12-17T18:59:46Z", "people": [person("antsujay")]}}


def play(w, runs=1, **job):
    out = subprocess.run(["node", "-e", HARNESS, str(JOB / "src/stats.js")], capture_output=True, text=True, timeout=120,
                         input=json.dumps({"world": w, "runs": runs, "now": T0, **job}))
    if out.returncode:
        raise AssertionError(out.stderr)
    return json.loads(out.stdout)


def core(run):
    return [a for a in run["asked"] if "/search/" not in a["url"]]


SMALL = [fork("wcygan/rattle", 34), fork("xymoxy/rattle", 21, ("a", "b", "c"), stars=6),
         fork("quiet/rattle", 0, pushed="2026-12-01T00:00:00Z"), fork("new/rattle", 0)]


# Skipped only on a machine without node; CI has it and must run these.
@unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
class Collect(unittest.TestCase):
    def test_with_a_token_the_first_runs_give_our_numbers_then_the_whole_table(self):
        got = play(world(SMALL), runs=3, token="tok")
        first = got["runs"][0]["wrote"]
        self.assertEqual(first["repo"], {"name": OURS, "stars": 24, "forks": 17, "ahead": 1028,
                                         "contributors": 22, "merged_prs": 433})
        doc = got["stored"]
        self.assertTrue(got["valid_stored"])
        self.assertTrue(doc["forks"]["complete"])
        self.assertEqual(doc["forks"]["rows"], [
            {"name": OURS, "ahead": 1028, "contributors": 22, "stars": 24},
            {"name": "wcygan/rattle", "ahead": 34, "contributors": 1, "stars": 0},
            {"name": "xymoxy/rattle", "ahead": 21, "contributors": 3, "stars": 6}])
        # every number was checked in the last run, and the date says so
        self.assertEqual(doc["updated"], "2026-12-20T12:10:00Z")
        self.assertEqual(doc["as_of"], doc["updated"])

    def test_the_token_goes_to_github_only_and_is_never_written(self):
        got = play(world(SMALL), runs=2, token="tok-SECRET")
        for run in got["runs"]:
            for a in run["asked"]:
                self.assertTrue(a["url"].startswith("https://api.github.com/"))
                self.assertEqual(a["auth"], "Bearer tok-SECRET")
        self.assertNotIn("SECRET", json.dumps([got["stored"], [(r["wrote"], r["reason"]) for r in got["runs"]]]))
        failed = play(world(SMALL), runs=1, token="tok-SECRET", fail=[dict(on="/search/issues", status=403)])
        self.assertNotIn("SECRET", failed["runs"][0]["reason"])
        for run in play(world(SMALL), runs=1)["runs"]:
            self.assertEqual({a["auth"] for a in run["asked"]}, {None})

    def test_every_run_stays_inside_githubs_hourly_limits(self):
        many = [fork(f"u{i}/rattle", i % 40, stars=i % 7, people=[f"x{j}" for j in range(i % 4 + 1)],
                     pushed="2026-12-19T00:00:00Z" if i % 3 else "2026-12-01T00:00:00Z") for i in range(260)]
        for token, runs in (("tok", 30), ("", 400)):
            with self.subTest(token=token):
                got = play(world(many), runs=runs, token=token)
                limits = got["limits"]
                cap = limits["withToken"] if token else limits["withoutToken"]
                self.assertLessEqual((cap + 1) * 12, 1000)  # an hour of runs, search call included, within the Actions token's limit
                if not token:
                    self.assertLessEqual(cap * 12, 60)  # an hour's runs fit GitHub's limit for an address with no token
                for run in got["runs"]:
                    self.assertTrue(run["ok"], run["reason"])
                    self.assertTrue(run["valid"])
                    self.assertLessEqual(len(core(run)), cap)
                    self.assertLessEqual(len(run["asked"]), cap + 1)
                    self.assertEqual(run["calls"], len(run["asked"]))
                    self.assertLessEqual(len(run["wrote"]["state"]["tracked"]), limits["tracked"])
                    self.assertLessEqual(len(run["wrote"]["state"]["queue"]), limits["queue"])
                doc = got["stored"]
                self.assertTrue(doc["forks"]["complete"])
                want = sorted(({"name": f["name"], "ahead": f["ahead"], "contributors": len(f["people"]), "stars": f["stars"]}
                               for f in many if f["ahead"] and f["pushed_at"] > "2026-12-17T18:59:46Z"),
                              key=lambda r: (-r["ahead"], -r["contributors"], -r["stars"], r["name"]))[:9]
                self.assertEqual(doc["forks"]["rows"][0]["name"], OURS)
                self.assertEqual(doc["forks"]["rows"][1:], want)

    def test_without_a_token_it_still_works_only_slower_and_says_how_old(self):
        got = play(world(SMALL), runs=12)
        first = got["runs"][0]
        self.assertTrue(first["ok"])
        self.assertEqual(first["wrote"]["repo"]["ahead"], 1028)
        self.assertFalse(first["wrote"]["forks"]["complete"])
        doc = got["stored"]
        self.assertTrue(doc["forks"]["complete"])
        self.assertEqual([r["name"] for r in doc["forks"]["rows"]], [OURS, "wcygan/rattle", "xymoxy/rattle"])
        self.assertLessEqual(doc["as_of"], doc["updated"])
        checks = [e["checked"] for n, e in doc["state"]["tracked"].items()]
        self.assertEqual(doc["as_of"], min(checks))

    def test_a_quiet_run_spends_few_calls(self):
        got = play(world(SMALL), runs=6, token="tok")
        last = got["runs"][-1]
        # us, the two tracked forks, one sweep page, one search: nothing is measured again
        self.assertEqual(len(last["asked"]), 5)
        self.assertFalse([a for a in last["asked"] if "/compare/" in a["url"] or "/contributors" in a["url"]])

    def test_new_commits_a_gone_fork_and_a_new_leader_show_up(self):
        changes = [{"at": 4, "name": "xymoxy/rattle", "set": {"ahead": 50, "pushed_at": "2026-12-20T12:15:00Z"}},
                   {"at": 4, "name": OURS, "set": {"ahead": 1030, "stars": 25, "pushed_at": "2026-12-20T12:16:00Z"}},
                   {"at": 6, "name": "wcygan/rattle", "set": {"gone": True}},
                   {"at": 8, "name": "new/rattle", "set": {"ahead": 2000, "pushed_at": "2026-12-20T12:40:00Z"}}]
        got = play(world([dict(f) for f in SMALL]), runs=16, token="tok", changes=changes)
        rows = lambda i: [(r["name"], r["ahead"]) for r in got["runs"][i]["wrote"]["forks"]["rows"]]
        self.assertEqual(rows(3), [(OURS, 1028), ("wcygan/rattle", 34), ("xymoxy/rattle", 21)])
        self.assertEqual(rows(4), [(OURS, 1030), ("xymoxy/rattle", 50), ("wcygan/rattle", 34)])
        self.assertEqual(got["runs"][4]["wrote"]["repo"]["stars"], 25)
        self.assertEqual(rows(6), [(OURS, 1030), ("xymoxy/rattle", 50)])
        # the file never hides that another fork has passed us
        self.assertEqual(rows(15), [("new/rattle", 2000), (OURS, 1030), ("xymoxy/rattle", 50)])

    def test_another_fork_counts_only_its_own_commits_and_people(self):
        # A fork that merged our main: the made-up GitHub answers only a
        # compare against our main, which holds just the fork's own commits,
        # so a fork measured against upstream (and credited with our work)
        # fails the run. Bots are left out; an author with no account counts once.
        w = world([{**fork("o/rattle", 5), "people": [person("antsujay"), person("me"), {"type": "Anonymous", "email": "Z@q", "name": "z"},
                                                     {"login": "dependabot[bot]", "type": "Bot"}]}])
        got = play(w, runs=3, token="tok")
        self.assertTrue(all(r["ok"] for r in got["runs"]), [r["reason"] for r in got["runs"]])
        self.assertEqual(got["stored"]["forks"]["rows"][1], {"name": "o/rattle", "ahead": 5, "contributors": 3, "stars": 0})
        many = world([fork("big/rattle", 250, people=[f"q{i}" for i in range(7)])])
        self.assertEqual(play(many, runs=3, token="tok")["stored"]["forks"]["rows"][1],
                         {"name": "big/rattle", "ahead": 250, "contributors": 7, "stars": 0})
        self.assertNotIn("Z@q", json.dumps(got["stored"]))  # no email address is kept

    def test_a_github_failure_writes_nothing_and_keeps_the_last_file(self):
        good = play(world(SMALL), runs=3, token="tok")["stored"]
        limited = {"message": "API rate limit exceeded for 203.0.113.9.", "documentation_url": "https://docs.github.com/"}
        cases = [
            dict(on=f"/repos/{OURS}", status=403, body=limited),
            dict(on=f"/repos/{OURS}", status=429, body=limited),
            dict(on="/search/issues", status=403, body=limited),
            dict(on="/repos/wcygan/rattle", status=403, body=limited),
            dict(on="/forks?", status=502, body="<html>bad gateway"),
            dict(on=f"/repos/{OURS}", status=500, body="oops"),
            dict(on=f"/repos/{OURS}", status=200, body="not json"),
            dict(on=f"/repos/{OURS}", status=200, body={"message": "Moved"}),
            dict(on=f"/repos/{OURS}", status=200, body=[]),
            dict(on=f"/repos/{OURS}", status=200, body={"full_name": OURS, "fork": True, "stargazers_count": "24"}),
            dict(on="/search/issues", status=200, body={"total_count": 433, "incomplete_results": True}),
            dict(on="/search/issues", status=200, body={"total_count": -1, "incomplete_results": False}),
            dict(on="/forks?", status=200, body={"message": "nope"}),
            dict(on="/repos/wcygan/rattle", status=200, body={"full_name": "wcygan/rattle", "fork": True, "stargazers_count": 1.5,
                                                              "pushed_at": "2026-12-19T00:00:00Z", "default_branch": "main"}),
            dict(on=f"/repos/{OURS}", throws=True),
            dict(on="/search/issues", throws=True),
        ]
        for case in cases:
            with self.subTest(case=case):
                got = play(world(SMALL), runs=1, token="tok", stored=good, fail=[case])
                self.assertFalse(got["runs"][0]["ok"])
                self.assertIsNone(got["runs"][0]["wrote"])
                self.assertEqual(got["stored"], good)

    def test_a_failure_in_the_middle_of_a_measure_writes_nothing(self):
        for on in ("/compare/", "/contributors"):
            for case in (dict(on=on, status=403), dict(on=on, status=200, body={"ahead_by": "many"}), dict(on=on, throws=True)):
                with self.subTest(case=case):
                    got = play(world(SMALL), runs=2, fail=[case])
                    self.assertEqual([r["ok"] for r in got["runs"]], [False, False])
                    self.assertIsNone(got["stored"])

    def test_it_picks_up_again_when_github_answers_again(self):
        got = play(world(SMALL), runs=6, token="tok", fail=[dict(on=f"/repos/{OURS}", status=403, **{"from": 2, "to": 3})])
        self.assertEqual([r["ok"] for r in got["runs"]], [True, True, False, False, True, True])
        self.assertEqual(got["stored"]["updated"], "2026-12-20T12:25:00Z")

    def test_a_bad_file_in_the_bucket_is_started_over_not_trusted(self):
        for stored in ({"version": 1, "repo": {"stars": "<img src=x>"}}, "garbage", [1], {"version": 2},
                       {"version": 1, "updated": T0, "as_of": T0, "repo": None, "forks": {"complete": True, "rows": []}, "state": {}}):
            with self.subTest(stored=stored):
                got = play(world(SMALL), runs=1, token="tok", stored=stored)
                self.assertTrue(got["runs"][0]["ok"])
                self.assertTrue(got["valid_stored"])
                self.assertEqual(got["stored"]["repo"]["stars"], 24)

    def test_its_own_check_refuses_rows_out_of_order_or_twice(self):
        good = play(world(SMALL), runs=3, token="tok")["stored"]
        swapped = json.loads(json.dumps(good))
        swapped["forks"]["rows"][1:] = swapped["forks"]["rows"][:0:-1]
        twice = json.loads(json.dumps(good))
        twice["forks"]["rows"][2] = dict(twice["forks"]["rows"][1])
        bad_name = json.loads(json.dumps(good))
        bad_name["forks"]["rows"][1]["name"] = "<b>/x"
        for doc in (swapped, twice, bad_name):
            # a file that fails the check is not used as the starting point
            got = play(world([]), runs=1, token="tok", stored=doc)
            self.assertEqual(got["stored"]["state"]["turn"], 1)


class Files(unittest.TestCase):
    def test_the_job_writes_only_after_a_good_run_and_never_prints_the_token(self):
        text = (JOB / "src/main.mjs").read_text(encoding="utf-8")
        self.assertEqual(text.count("writeFile("), 3)  # the file, its text table, its drawn one: all after the check
        self.assertLess(text.index("if (!got.ok)"), text.index("writeFile("))
        self.assertLess(text.index("writeFile(file,"), text.index('"README.md"'))
        self.assertIn("process.env.GITHUB_TOKEN", text)
        self.assertNotIn("fetch(", (JOB / "src/table.js").read_text(encoding="utf-8"))
        self.assertNotRegex((JOB / "src/readme.js").read_text(encoding="utf-8"), r"fetch\(|<svg|<img|!\[")
        for name in ("src/main.mjs", "src/stats.js", "src/readme.js", "src/table.js", "publish.sh"):
            code = (JOB / name).read_text(encoding="utf-8")
            self.assertNotRegex(code, r"console\.(log|error)\([^)]*token", name)
            self.assertNotRegex(code, r"gh[pousr]_[A-Za-z0-9]{20,}|github_pat_", name)
        urls = set(re.findall(r"https?://[^\s\"'`]+", (JOB / "src/stats.js").read_text(encoding="utf-8")))
        self.assertEqual(urls, {"https://api.github.com"})
        self.assertEqual(json.loads((JOB / "package.json").read_text(encoding="utf-8"))["type"], "module")

    def test_the_workflow_starts_its_own_next_run_with_no_secret(self):
        text = (JOB / "stats.yml").read_text(encoding="utf-8")
        body = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("#"))
        # the timer only starts a broken chain again: each run waits five minutes, then starts the next, worked or not
        self.assertIn('cron: "7,22,37,52 * * * *"', body)
        self.assertIn("contents: write", body)
        self.assertIn("actions: write", body)
        self.assertIn("environment: every-five-minutes", body)
        self.assertIn("concurrency:\n  group: stats\n", body)  # never two chains
        self.assertNotIn("cancel-in-progress", body)
        self.assertTrue(body.rstrip().endswith("run: gh workflow run stats.yml -R openrattleorg/stats"), body[-200:])
        self.assertIn("if: ${{ !cancelled() }}", body[body.index("- name: Start the next run"):])
        self.assertNotIn("secrets.", body)
        self.assertNotRegex(body, r"pull_request|issue_comment|push:")  # nobody else's code or text reaches it
        self.assertIn("github.repository == 'openrattleorg/stats'", body)
        self.assertIn("persist-credentials: false", body)  # the rattle checkout gets no token
        self.assertIn("run: code/tools/site-stats/publish.sh data", body)
        # the job, and what the support tables are made of (the checklist is at the top, which always comes along)
        self.assertIn("sparse-checkout: |\n            tools/site-stats\n            .github/scripts\n            site\n", body)
        for pin in re.findall(r"uses: (\S+)", body):
            self.assertRegex(pin, r"@[0-9a-f]{40}$")

    def test_publish_commits_its_own_files_and_never_forces(self):
        text = (JOB / "publish.sh").read_text(encoding="utf-8")
        self.assertTrue(os.access(JOB / "publish.sh", os.X_OK))
        self.assertIn("set -euo pipefail", text)
        self.assertIn('node "$here/src/main.mjs" "$data/stats.json"', text)
        self.assertIn("for file in stats.json README.md forks.svg forks-dark.svg sponsors.json sponsors.svg sponsors-dark.svg; do", text)  # these and nothing else
        self.assertNotRegex(text, r"git add (-A|\.|--all)|--force|push -f|set -x")
        self.assertIn("then git add tables; fi", text)
        self.assertIn("if git push -q; then exit 0; fi", text)

    def publish(self, tmp, during):
        """publish.sh against a local bare repo and a stand-in job; `during` runs just before the push."""
        tmp = Path(tmp)
        code, bare, data = tmp / "code", tmp / "bare.git", tmp / "data"
        job = code / "tools/site-stats"
        env = {"PATH": os.environ["PATH"], "HOME": str(tmp), "GIT_CONFIG_NOSYSTEM": "1"}

        def git(*args, cwd=tmp):
            return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=cwd, env=env, check=True,
                                  capture_output=True, text=True).stdout.strip()

        git("init", "-q", "--bare", "-b", "main", str(bare))
        git("clone", "-q", str(bare), str(data))
        git("checkout", "-q", "-B", "main", cwd=data)
        (data / "stats.json").write_text("old\n", encoding="utf-8")
        git("add", "stats.json", cwd=data)
        git("commit", "-q", "-m", "first", cwd=data)
        git("push", "-q", "-u", "origin", "main", cwd=data)
        (job / "src").mkdir(parents=True)
        shutil.copy(JOB / "publish.sh", job / "publish.sh")
        (job / "src/main.mjs").write_text(
            'import { appendFileSync, writeFileSync } from "node:fs";\n'
            'appendFileSync(new URL("rounds", import.meta.url), "x");\n'
            'writeFileSync(process.argv[2], JSON.stringify({ forks: { complete: !!process.env.WHOLE } }, null, 1) + "\\n");\n',
            encoding="utf-8")
        (job / "src/sponsors.mjs").write_text(
            'import { writeFileSync } from "node:fs";\n'
            'if (process.env.NO_SPONSORS) process.exit(1);\n'
            'for (const f of ["sponsors.json", "sponsors.svg", "sponsors-dark.svg"]) writeFileSync(process.argv[2] + "/" + f, "s\\n");\n',
            encoding="utf-8")
        (code / ".github/scripts").mkdir(parents=True)
        (code / ".github/scripts/support_matrix.py").write_text(
            "import os, pathlib, sys\n"
            "if os.environ.get('NO_TABLES'): sys.exit(3)\n"
            "assert sys.argv[1] == '--publish' and sys.argv[3] == '--as-of' and len(sys.argv[4]) == 20, sys.argv\n"
            "d = pathlib.Path(sys.argv[2]) / 'tables'\n"
            "[p.unlink() for p in d.glob('*')]\n"
            "d.mkdir(exist_ok=True)\n"
            "(d / 'new.svg').write_text(sys.argv[4])\n", encoding="utf-8")
        git("init", "-q", str(code))
        git("commit", "-q", "--allow-empty", "-m", "main", cwd=code)
        during(git, bare, tmp)
        done = subprocess.run(["bash", str(job / "publish.sh"), str(data)], env={**env, **self.extra},
                              capture_output=True, text=True)
        rounds = len((job / "src/rounds").read_text(encoding="utf-8"))
        return done, rounds, git("log", "-1", "--format=%an", "main", cwd=bare)

    extra = {}

    @unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
    def test_a_refused_push_is_harmless_only_when_another_writer_pushed(self):
        def nothing(git, bare, tmp):
            pass

        def other_writer(git, bare, tmp):
            git("clone", "-q", str(bare), str(tmp / "other"))
            git("commit", "-q", "--allow-empty", "-m", "other", cwd=tmp / "other")
            git("push", "-q", cwd=tmp / "other")

        def refuse(git, bare, tmp):
            hook = bare / "hooks/pre-receive"
            hook.parent.mkdir(exist_ok=True)
            hook.write_text("#!/bin/sh\nexit 1\n", encoding="utf-8")
            hook.chmod(0o755)

        for during, code, says in ((nothing, 0, ""), (other_writer, 0, "its file stands"), (refuse, 1, "nobody else pushed")):
            with self.subTest(during.__name__), tempfile.TemporaryDirectory() as tmp:
                done, rounds, author = self.publish(tmp, during)
                self.assertEqual(done.returncode, code, done.stderr)
                self.assertIn(says, done.stdout + done.stderr)
                self.assertEqual(rounds, 4)  # the table is not whole: the run does all its rounds
                if during is nothing:
                    self.assertEqual(author, "github-actions[bot]")
        self.extra = {"WHOLE": "1"}
        with tempfile.TemporaryDirectory() as tmp:
            done, rounds, author = self.publish(tmp, nothing)
            self.assertEqual((done.returncode, rounds, author), (0, 1, "github-actions[bot]"))

    @unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
    def test_the_support_tables_go_out_with_the_numbers_and_never_hold_them_back(self):
        def old_table(git, bare, tmp):
            (tmp / "data/tables").mkdir()
            (tmp / "data/tables/gone.svg").write_text("old", encoding="utf-8")
            git("add", "tables", cwd=tmp / "data")
            git("commit", "-q", "-m", "tables", cwd=tmp / "data")
            git("push", "-q", cwd=tmp / "data")

        sponsors = ["sponsors-dark.svg", "sponsors.json", "sponsors.svg"]

        def files(tmp):
            return subprocess.run(["git", "ls-tree", "-r", "--name-only", "main"], cwd=Path(tmp) / "bare.git", check=True,
                                  capture_output=True, text=True).stdout.split()

        with tempfile.TemporaryDirectory() as tmp:
            done, _, author = self.publish(tmp, old_table)
            self.assertEqual((done.returncode, author), (0, "github-actions[bot]"), done.stderr)
            self.assertEqual(files(tmp), [*sponsors, "stats.json", "tables/new.svg"])  # a table that is gone goes away
        self.extra = {"NO_TABLES": "1"}
        with tempfile.TemporaryDirectory() as tmp:
            done, _, author = self.publish(tmp, old_table)
            self.assertEqual((done.returncode, author), (1, "github-actions[bot]"))  # the numbers are out, and the run is red
            self.assertIn("the support tables were not made", done.stderr)
            self.assertEqual(files(tmp), [*sponsors, "stats.json", "tables/gone.svg"])
        self.extra = {"NO_SPONSORS": "1"}  # the sponsor list has the same rule
        with tempfile.TemporaryDirectory() as tmp:
            done, _, author = self.publish(tmp, old_table)
            self.assertEqual((done.returncode, author), (1, "github-actions[bot]"))
            self.assertIn("the sponsor list was not made", done.stderr)
            self.assertNotIn("the support tables were not made", done.stderr)
            self.assertEqual(files(tmp), ["stats.json", "tables/new.svg"])

    def test_nobodys_computer_writes_the_numbers(self):
        self.assertFalse((JOB / "desktop.py").exists())
        for rel in ("AGENTS.md", ".github/workflows/welcome.yml", "PROVIDER-SETUP.yaml", "tools/site-stats/README.md",
                    "tools/site-stats/publish.sh", "tools/site-stats/stats.yml"):
            self.assertNotRegex((ROOT / rel).read_text(encoding="utf-8"), r"site-stats/desktop|desktop\.py|launchd", rel)

    def test_the_alarm_opens_one_issue_when_the_file_stops_and_closes_it_after(self):
        text = (ROOT / ".github/workflows/welcome.yml").read_text(encoding="utf-8")
        step = text[text.index("- name: Say so when the page's live numbers have stopped updating"):]
        self.assertIn('STALE_HOURS: "12"', step)
        self.assertIn("url=https://raw.githubusercontent.com/openrattleorg/stats/main/stats.json", step)
        self.assertIn("|| exit 0", step)         # the file cannot be fetched right now: that proves nothing
        self.assertIn("*) exit 0 ;;", step)
        self.assertIn('if [ -z "$open" ]; then', step)  # never a second issue
        self.assertIn('gh issue close "$open"', step)
        self.assertNotIn("secrets.", step)
        self.assertNotIn("actions/checkout", text)  # the workflow still runs nobody's code


# Skipped only on a machine without node; CI has it and must run these.
@unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
class Readme(unittest.TestCase):
    NUMBERS = json.loads((JOB / "numbers.json").read_text(encoding="utf-8"))["numbers"]

    def write(self, doc, numbers=None):
        code = ("import(process.argv.at(-1)).then((m) => { const j = JSON.parse(require('fs').readFileSync(0, 'utf8'));"
                " console.log(JSON.stringify({ md: m.readme(j.doc, j.numbers) })); })")
        out = subprocess.run(["node", "-e", code, str(JOB / "src/readme.js")], capture_output=True, text=True, timeout=60,
                             input=json.dumps({"doc": doc, "numbers": numbers or self.NUMBERS}))
        self.assertEqual(out.returncode, 0, out.stderr)
        return json.loads(out.stdout)["md"]

    def rows(self, md):
        """Every table row of the page as its list of cells, header and rule rows included."""
        return [[c.strip() for c in line.strip("|").split("|")] for line in md.splitlines() if line.startswith("|")]

    def test_the_file_holds_every_number_in_the_list_and_no_other(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        self.assertEqual(set(doc["repo"]) - {"name"}, {n["key"] for n in self.NUMBERS})

    def test_the_readme_is_text_with_the_files_numbers_its_date_and_the_whole_table(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        self.assertTrue(doc["forks"]["complete"])
        md = self.write(doc)
        rows = self.rows(md)
        shown = [n for n in self.NUMBERS if "readme" in n["shown"]]
        self.assertTrue(shown)
        self.assertEqual(rows[2:2 + len(shown)], [[n["label"], str(doc["repo"][n["key"]])] for n in shown])
        self.assertIn("Counted 20 December 2026, " + doc["as_of"][11:16] + " UTC.", md)
        for i, r in enumerate(doc["forks"]["rows"], 1):
            link = f"[{r['name']}](https://github.com/{r['name']})"
            name = f"{i}. **{link}**" if r["name"] == "openrattleorg/rattle" else f"{i}. {link}"
            work = [f"{n}&nbsp;{one if n == 1 else many}" for n, one, many in (
                (r["ahead"], "commit", "commits"), (r["contributors"], "person", "people"), (r["stars"], "star", "stars"))]
            self.assertIn([name, " · ".join(work)], rows)
        # Text and nothing else: no picture, no raw HTML, nothing that loads or runs.
        self.assertNotRegex(md, r"!\[|<[a-zA-Z/!]|\.svg|\.png|javascript:")
        # Two columns: three number columns beside a fork's name scroll sideways on GitHub's phone page (324px).
        self.assertEqual({len(r) for r in rows}, {2})
        self.assertRegex(md, r"\| \d+&nbsp;commits? · \d+&nbsp;(person|people) · \d+&nbsp;stars? \|")
        self.assertTrue(md.endswith("\n") and not md.endswith("\n\n"))

    def test_the_readme_has_no_fork_table_until_every_fork_was_looked_at(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        doc["forks"]["complete"] = False  # as the file is while the job is still going through the forks
        md = self.write(doc)
        self.assertEqual(len(self.rows(md)), 2 + 4)
        self.assertNotIn("ranked", md)
        self.assertIsNone(self.write({**doc, "repo": None}))
        self.assertIsNone(self.write(None))

    def test_a_new_number_is_one_line_in_the_list(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        numbers = [{**n, "shown": ["readme"], "format": "grouped", "label": "Forks & |more|"} if n["key"] == "forks" else n for n in self.NUMBERS]
        doc["repo"]["forks"] = 12345
        self.assertIn("| Forks &#38; &#124;more&#124; | 12,345 |", self.write(doc, numbers))

    def test_a_forks_name_is_written_as_text_whatever_it_holds(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        for bad in ("<script>alert(1)</script>/" + "x" * 60, "a/b](https://evil.example) [c", "a|b/c\n# Title", "@someone/`x`", "a/b/c"):
            doc["forks"]["rows"][1]["name"] = bad
            md = self.write(doc)
            line = next(l for l in md.splitlines() if l.startswith("| 2. "))
            self.assertEqual(line.count("|"), 3, line)        # still one row of two cells
            self.assertNotRegex(re.sub(r"&#\d+;", "", line), r"[<>\[\]()`@#*_~]|&(?!nbsp;)", line)  # nothing Markdown or HTML reads as markup, no mention
            self.assertEqual(len(md.splitlines()), len(self.write({**doc, "forks": {"complete": True, "rows": doc["forks"]["rows"][:1] + [dict(doc["forks"]["rows"][1], name="a/b")] + doc["forks"]["rows"][2:]}}).splitlines()))
        doc["forks"]["rows"][1]["name"] = "<script>alert(1)</script>/" + "x" * 60
        self.assertIn("| 2. &#60;script&#62;alert&#40;1&#41;&#60;/script&#62;/" + "x" * 33 + "&#8230; | ", self.write(doc))


# Skipped only on a machine without node; CI has it and must run these.
@unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
class Table(unittest.TestCase):
    """The fork table drawn for the front page of rattle's README."""
    SVG = "{http://www.w3.org/2000/svg}"

    def draw(self, doc, theme="light"):
        code = ("import(process.argv.at(-1)).then((m) => { const j = JSON.parse(require('fs').readFileSync(0, 'utf8'));"
                " console.log(JSON.stringify({ svg: m.table(j.doc, j.theme) })); })")
        out = subprocess.run(["node", "-e", code, str(JOB / "src/table.js")], capture_output=True, text=True, timeout=60,
                             input=json.dumps({"doc": doc, "theme": theme}))
        self.assertEqual(out.returncode, 0, out.stderr)
        return json.loads(out.stdout)["svg"]

    def texts(self, svg):
        return [t.text for t in ElementTree.fromstring(svg).iter(self.SVG + "text")]

    def test_it_shows_every_row_of_the_file_in_order_with_its_date(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        want = ["#", "Fork", "Commits", "People", "Stars"]
        for i, r in enumerate(doc["forks"]["rows"], 1):
            want += [str(i), r["name"], str(r["ahead"]), str(r["contributors"]), str(r["stars"])]
        for theme in ("light", "dark"):
            got = self.texts(self.draw(doc, theme))
            self.assertEqual(got[:-1], want)
            self.assertIn("Counted 20 December 2026, " + doc["as_of"][11:16] + " UTC.", got[-1])
        self.assertNotEqual(self.draw(doc, "light"), self.draw(doc, "dark"))

    def test_it_shrinks_with_the_page_and_loads_and_runs_nothing(self):
        svg = self.draw(play(world(SMALL), runs=12, token="tok")["stored"])
        root = ElementTree.fromstring(svg)
        self.assertEqual(root.get("viewBox"), f"0 0 {root.get('width')} {root.get('height')}")
        self.assertEqual({e.tag for e in root.iter()}, {self.SVG + t for t in ("svg", "title", "rect", "path", "text")})
        self.assertNotRegex(svg, r"href|url\(|<script|\son\w+=")

    def test_a_forks_name_is_only_ever_text(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        for bad in ("</text><script>alert(1)</script>", 'a" onload="x', "a&b/c", "x" * 90):
            doc["forks"]["rows"][1]["name"] = bad
            self.assertIn(bad if len(bad) <= 27 else bad[:26] + "…", self.texts(self.draw(doc)))

    def test_nothing_is_drawn_until_every_fork_was_looked_at(self):
        doc = play(world(SMALL), runs=12, token="tok")["stored"]
        doc["forks"]["complete"] = False
        self.assertIsNone(self.draw(doc))
        self.assertIsNone(self.draw(None))


if __name__ == "__main__":
    unittest.main()
