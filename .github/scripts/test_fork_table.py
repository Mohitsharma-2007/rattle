import re
import unittest

import fork_table as ft


def row(name, ahead, contributors=1, stars=0):
    return {"name": name, "ahead": ahead, "contributors": contributors, "stars": stars}


class ForkTable(unittest.TestCase):
    def test_rank_puts_most_commits_first_then_contributors_then_stars(self):
        rows = ft.rank([row("a/x", 3), row("b/x", 9), row("c/x", 3, 2), row("d/x", 3, 2, 5)])
        self.assertEqual([r["name"] for r in rows], ["b/x", "d/x", "c/x", "a/x"])

    def test_claim_holds_only_when_we_lead(self):
        self.assertEqual(ft.problems([row(ft.OURS, 70), row("o/x", 23)]), [])
        self.assertTrue(ft.problems(ft.rank([row(ft.OURS, 20), row("o/x", 23)])))
        self.assertTrue(ft.problems([]))

    def test_contributors_count_every_page_and_leave_out_bots(self):
        def c(sha, login, email="x@y", kind="User"):
            return {"sha": sha, "author": {"login": login, "type": kind} if login else None,
                    "commit": {"author": {"email": email}}}
        pages = [{"ahead_by": 6, "commits": [c("1", "a"), c("2", "a")]},
                 {"ahead_by": 6, "commits": [c("3", "b"), c("4", None, "Z@q"), c("5", None, "z@q"),
                                             c("6", "github-actions[bot]", kind="Bot")]}]
        fork = {"pushed_at": "2", "owner": {"login": "o"}, "name": "r", "default_branch": "main",
                "full_name": "o/r", "stargazers_count": 1}
        real = ft.gh_pages
        ft.gh_pages = lambda path: pages
        try:
            got = ft.measure(fork, "1", set())
        finally:
            ft.gh_pages = real
        self.assertEqual(got["contributors"], 3)  # a, b and z@q; not the bot
        self.assertEqual(got["ahead"], 6)

    def test_another_fork_is_not_credited_with_our_commits(self):
        # A fork that merged our main: only its own commit counts, and only upstream is compared with it.
        asked = []
        commit = lambda sha, login: {"sha": sha, "author": {"login": login, "type": "User"}, "commit": {"author": {"email": "e"}}}
        real = ft.gh_pages
        ft.gh_pages = lambda path: asked.append(path) or [{"commits": [commit("o1", "us"), commit("o2", "us"), commit("z1", "zed")]}]
        try:
            got = ft.measure({"pushed_at": "2", "owner": {"login": "Zdgsd"}, "name": "rattle", "default_branch": "main",
                              "full_name": "Zdgsd/rattle", "stargazers_count": 0}, "1", {"o1", "o2"})
            none = ft.measure({"pushed_at": "2", "owner": {"login": "Y"}, "name": "rattle", "default_branch": "main",
                               "full_name": "Y/rattle", "stargazers_count": 0}, "1", {"o1", "o2", "z1"})
        finally:
            ft.gh_pages = real
        self.assertEqual((got["ahead"], got["contributors"]), (1, 1))
        self.assertIsNone(none)
        self.assertTrue(all(p.startswith(f"repos/{ft.UPSTREAM}/compare/main...") for p in asked), asked)

    def test_a_failed_compare_is_not_read_as_a_fork_with_nothing_new(self):
        # A rate limit or a 5xx must stop the build: dropping the fork would let a false ranking publish.
        fork = {"pushed_at": "2", "owner": {"login": "o"}, "name": "r", "default_branch": "main",
                "full_name": "o/r", "stargazers_count": 1}

        def failing(err):
            def gh_pages(path):
                raise ft.subprocess.CalledProcessError(1, ["gh", "api", path], "", err)
            return gh_pages

        real = ft.gh_pages
        try:
            for err in ("gh: Not Found (HTTP 404)", "HTTP 404: Not Found"):
                with self.subTest(err=err):
                    ft.gh_pages = failing(err)
                    self.assertIsNone(ft.measure(fork, "1", set()))
            for err in ("gh: API rate limit exceeded (HTTP 403)", "gh: Server Error (HTTP 502)",
                        "gh: Service Unavailable (HTTP 503)"):
                with self.subTest(err=err):
                    ft.gh_pages = failing(err)
                    with self.assertRaises(ft.subprocess.CalledProcessError):
                        ft.measure(fork, "1", set())
        finally:
            ft.gh_pages = real

    def test_ours_are_our_commits_less_upstreams_with_no_compare_across_networks(self):
        # Works the same once our repository is no longer a fork: no compare between the two is asked.
        asked = []
        commit = lambda sha, login: {"sha": sha, "author": {"login": login, "type": "User"}, "commit": {"author": {"email": "e"}}}
        answers = {f"repos/{ft.OURS}/": [[commit("u1", "up"), commit("m1", "me")], [commit("m2", "you")]],
                   f"repos/{ft.UPSTREAM}/": [[commit("u1", "up")]]}
        real = ft.gh_pages
        ft.gh_pages = lambda path: asked.append(path) or next(v for k, v in answers.items() if path.startswith(k))
        try:
            repo = {"created_at": "2026-01-01T00:00:00Z", "default_branch": "main", "stargazers_count": 41}
            got = ft.measure_ours(repo, ft.own_commits(repo))
        finally:
            ft.gh_pages = real
        self.assertEqual(got, {"name": ft.OURS, "ahead": 2, "contributors": 2, "stars": 41})
        self.assertFalse([p for p in asked if "/compare/" in p], asked)
        self.assertTrue(all("since=2026-01-01T00:00:00Z" in p for p in asked), asked)

    def test_a_rate_limited_read_waits_and_tries_again(self):
        class Run:
            def __init__(self, code, out="", err=""):
                self.returncode, self.stdout, self.stderr, self.args = code, out, err, []
        answers = [Run(1, err="gh: API rate limit exceeded (HTTP 403)"),
                   Run(0, out='{"resources": {"core": {"reset": 0}}}'),
                   Run(0, out="[[1, 2]]")]
        slept = []
        real_run, real_sleep = ft.subprocess.run, ft.time.sleep
        ft.subprocess.run = lambda *a, **k: answers.pop(0)
        ft.time.sleep = slept.append
        try:
            self.assertEqual(ft.gh_pages("x"), [[1, 2]])
        finally:
            ft.subprocess.run, ft.time.sleep = real_run, real_sleep
        self.assertEqual(len(slept), 1)

    def test_a_count_reads_one_page_only(self):
        class Run:
            returncode, stdout, stderr, args = 0, '{"total_count": 7}', "", []
        calls = []
        real_run = ft.subprocess.run
        ft.subprocess.run = lambda cmd, **k: calls.append(cmd) or Run()
        try:
            self.assertEqual(ft.gh("search/x", every=False), {"total_count": 7})
            ft.subprocess.run = lambda cmd, **k: calls.append(cmd) or type("R", (Run,), {"stdout": "[[1], [2]]"})()
            self.assertEqual(ft.gh("list/x"), [1, 2])
        finally:
            ft.subprocess.run = real_run
        self.assertNotIn("--paginate", calls[0])
        self.assertIn("--paginate", calls[1])

    def test_a_plain_failure_is_not_retried(self):
        class Run:
            returncode, stdout, stderr, args = 1, "", "HTTP 404: Not Found", []
        calls = []
        real_run = ft.subprocess.run
        ft.subprocess.run = lambda *a, **k: calls.append(1) or Run()
        try:
            with self.assertRaises(ft.subprocess.CalledProcessError):
                ft.gh_pages("x")
        finally:
            ft.subprocess.run = real_run
        self.assertEqual(len(calls), 1)

    def test_splice_replaces_only_between_markers_and_escapes(self):
        page = f"head {ft.START}old{ft.END} tail"
        out = ft.splice(page, ft.render([row(ft.OURS, 5), row("<b>/x", 1)]))
        self.assertTrue(out.startswith("head ") and out.endswith(" tail"))
        self.assertNotIn("old", out)
        self.assertIn("&lt;b&gt;/x", out)
        self.assertIn('<tr class="ours"><td>1</td>', out)
        self.assertEqual(out.count(ft.START), 1)

    VALUES = {"ahead": 1028, "contributors": 22, "merged_prs": 433, "stars": 24, "forks": 17}

    def test_stats_block_holds_our_numbers_and_the_build_time(self):
        from datetime import datetime, timezone
        now = datetime(2026, 12, 5, 7, 8, 9, tzinfo=timezone.utc)
        block = ft.render_stats(self.VALUES, now)
        for key, n in (("ahead", 1028), ("contributors", 22), ("merged_prs", 433), ("stars", 24)):
            self.assertIn(f'<dd data-stat="{key}">{n}</dd>', block)
        self.assertNotIn('data-stat="forks"', block)  # numbers.json does not show it on the page
        self.assertIn('data-built="2026-12-05T07:08:09Z">as of 5 December 2026</span>', block)
        page = f"a {ft.START}t{ft.END} b {ft.STATS_START}old{ft.STATS_END} c"
        out = ft.splice(page, block, ft.STATS_START, ft.STATS_END)
        self.assertEqual(out, f"a {ft.START}t{ft.END} b {block} c")

    def test_the_stats_block_is_one_cell_for_each_number_the_list_shows_on_the_page(self):
        from datetime import datetime, timezone
        real = ft.NUMBERS
        try:
            ft.NUMBERS = real + [{"key": "downloads", "label": "Downloads & installs", "short": "Downloads", "format": "grouped",
                                  "live": None, "shown": ["page"]}]
            block = ft.render_stats({**self.VALUES, "downloads": 1234567}, datetime(2026, 12, 5, tzinfo=timezone.utc))
            self.assertIn('<div><dt>Downloads &amp; installs</dt><dd data-stat="downloads" data-format="grouped">1,234,567</dd></div>', block)
            self.assertEqual(block.count("<dd "), 5)
        finally:
            ft.NUMBERS = real

    def test_a_number_is_filled_in_wherever_the_page_shows_it(self):
        page = ('<p>Join <strong data-stat="stars">0</strong> others. <span class="n" data-stat="forks" id="f">?</span> forks, '
                '<b data-stat="ahead" data-format="grouped">1</b> commits.</p>')
        out = ft.fill(page, self.VALUES)
        self.assertEqual(out, '<p>Join <strong data-stat="stars">24</strong> others. <span class="n" data-stat="forks" id="f">17</span> forks, '
                              '<b data-stat="ahead">1028</b> commits.</p>')
        self.assertEqual(ft.fill(out, self.VALUES), out)
        real = ft.NUMBERS
        try:
            ft.NUMBERS = [{**n, "format": "grouped"} if n["key"] == "ahead" else n for n in real]
            self.assertIn('<b data-stat="ahead" data-format="grouped">1,028</b>', ft.fill(page, self.VALUES))
        finally:
            ft.NUMBERS = real

    def test_a_place_for_a_number_nobody_defined_stops_the_build(self):
        for page in ('<b data-stat="downloads">7</b>', '<b data-stat="stars"><i>7</i></b>', '<img data-stat="stars">'):
            with self.subTest(page=page), self.assertRaises(ValueError):
                ft.fill(page, self.VALUES)

    def test_the_list_of_numbers_is_whole_and_the_readme_types_no_count(self):
        keys = [n["key"] for n in ft.NUMBERS]
        self.assertEqual(len(keys), len(set(keys)))
        for n in ft.NUMBERS:
            self.assertEqual(set(n), {"key", "label", "short", "format", "live", "shown"}, n)
            self.assertRegex(n["key"], r"^[a-z][a-z_]{0,30}$")
            self.assertIn(n["format"], ft.FORMATS)
            self.assertIn(n["live"], ("repo", "compare", "search", None))
            self.assertLessEqual(set(n["shown"]), {"page", "readme"})
            self.assertTrue(n["label"] and n["short"] and len(n["short"]) <= 16)
        readme = (ft.ROOT / "README.md").read_text(encoding="utf-8")
        block = readme[readme.index(ft.START):readme.index(ft.END)]
        self.assertIn('href="https://github.com/openrattleorg/stats#readme"', block)  # the text table the stats job writes
        self.assertIn("](https://openrattle.org/#forks)", block)
        self.assertNotRegex(re.sub(r"\(https?://[^)]*\)", "", block), r"\d")  # no count, no date: the live table carries both
        # The table itself stands on the front page, drawn again by the stats job; links alone are not a table.
        for name in ("forks.svg", "forks-dark.svg"):
            self.assertIn(f'="https://raw.githubusercontent.com/openrattleorg/stats/main/{name}"', block)
        self.assertRegex(block, r'<img alt="[^"]{40,}" src=')
        self.assertNotIn("card.svg", readme)
        self.assertNotIn("render_md", (ft.ROOT / ".github/scripts/fork_table.py").read_text(encoding="utf-8"))

    def test_the_committed_page_has_both_blocks_and_they_agree(self):
        import re
        page = (ft.ROOT / "site/index.html").read_text(encoding="utf-8")
        for mark in (ft.START, ft.END, ft.STATS_START, ft.STATS_END):
            self.assertEqual(page.count(mark), 1, mark)
        ours = re.search(r'<tr class="ours"><td>1</td><td>.*?</td><td>(\d+)</td><td>(\d+)</td><td>(\d+)</td></tr>', page)
        self.assertTrue(ours, "our row is first in the committed table")
        stat = dict(re.findall(r'<dd data-stat="(\w+)"[^>]*>([\d,]+)</dd>', page))
        self.assertEqual(ft.fill(page, {k: int(v.replace(",", "")) for k, v in stat.items()}), page)  # every place on the page is one fill() knows
        self.assertEqual((stat["ahead"], stat["contributors"], stat["stars"]), ours.groups())
        self.assertRegex(page, r'data-built="\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ"')


if __name__ == "__main__":
    unittest.main()
