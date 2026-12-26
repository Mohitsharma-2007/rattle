# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle search`: what matches, in which order, how it is shown, and how
the two sources (a folder of package files, and the search.json of a site) are read. No test
opens a connection: `fetch` is replaced by a fake that serves a text and records the address.

Run: python3 -m unittest discover -s tests -v
"""

import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, cargo_rattle, run_cargo_rattle
from test_update import FakeIndex


def listing(name, version="0.1.0", description="", yanked=False):
    return {"name": name, "version": version, "description": description, "yanked": yanked}


class SearchTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name)
        self.index = FakeIndex(self.dir / "index")

    def add(self, name, versions, description="", yanked=()):
        self.index.add(name, versions, yanked=yanked)
        path = self.index.folder / "packages" / name[:2] / (name + ".json")
        # newline="": the index is `\n` on every system (read_lines), not `\r\n` on Windows
        path.write_text(path.read_text(encoding="utf-8").replace(
            '"license"', '"description":%s,"license"' % json.dumps(description)),
            encoding="utf-8", newline="")

    def run_search(self, *argv, code=0, index=None):
        with _cwd(self.dir):
            got, out, err = run_cargo_rattle("search", "--index", index or str(self.index.folder),
                                             *argv)
        self.assertEqual(got, code, out + err)
        return out, err

    def run_site(self, body, *argv, code=0, index="https://crates.openrattle.org/index/"):
        asked = []

        def fake(url, most, missing_ok=False):
            asked.append((url, most, missing_ok))
            return body

        with mock.patch.object(cargo_rattle, "fetch", fake):
            out, err = self.run_search(*argv, code=code, index=index)
        return out, err, asked

    # --- a folder

    def test_a_folder_is_searched_by_name_and_by_description(self):
        self.add("http", {"0.1.0": {}}, "An HTTP parser")
        self.add("ascii", {"0.2.0": {}}, "ASCII text helpers")
        out, _ = self.run_search("parser")
        self.assertEqual(out, 'http = "0.1.0"    # An HTTP parser\n')
        out, _ = self.run_search("ASCII")
        self.assertEqual(out, 'ascii = "0.2.0"    # ASCII text helpers\n')

    def test_every_word_has_to_match_and_case_is_ignored(self):
        self.add("http", {"0.1.0": {}}, "An HTTP parser")
        self.add("httpx", {"0.1.0": {}}, "Another thing")
        out, _ = self.run_search("HTTP", "Parser")
        self.assertEqual(out.count("\n"), 1)
        self.assertIn("http =", out)

    def test_the_latest_version_that_is_not_yanked_is_shown(self):
        self.add("http", {"0.1.0": {}, "0.1.1": {}, "0.1.2": {}}, "x", yanked=["0.1.2"])
        out, _ = self.run_search("http")
        self.assertIn('http = "0.1.1"', out)
        self.assertNotIn("yanked", out)

    def test_a_package_with_every_version_yanked_is_shown_with_its_newest_and_the_mark(self):
        self.add("http", {"0.1.0": {}, "0.1.1": {}}, "x", yanked=["0.1.0", "0.1.1"])
        out, _ = self.run_search("http")
        self.assertIn('http = "0.1.1"    # (yanked) x', out)

    def test_a_package_without_a_description_has_no_hash_mark(self):
        self.index.add("http", {"0.1.0": {}})
        out, _ = self.run_search()
        self.assertEqual(out, 'http = "0.1.0"\n')

    def test_the_best_match_comes_first(self):
        self.add("zhttp", {"0.1.0": {}}, "contains it")
        self.add("httpx", {"0.1.0": {}}, "starts with it")
        self.add("http", {"0.1.0": {}}, "is it")
        self.add("other", {"0.1.0": {}}, "has http in the description")
        out, _ = self.run_search("http")
        self.assertEqual([l.split(" ")[0] for l in out.splitlines()],
                         ["http", "httpx", "zhttp", "other"])

    def test_a_query_of_no_words_lists_every_package_by_name(self):
        for name in ("ccc", "aaa", "bbb"):
            self.index.add(name, {"0.1.0": {}})
        out, _ = self.run_search()
        self.assertEqual([l.split(" ")[0] for l in out.splitlines()], ["aaa", "bbb", "ccc"])

    def test_the_hash_marks_line_up(self):
        self.add("http", {"0.1.0": {}}, "one")
        self.add("httpclient", {"0.1.0": {}}, "two")
        out, _ = self.run_search("http")
        self.assertEqual({l.index("#") for l in out.splitlines()}, {len('httpclient = "0.1.0"') + 4})

    def test_limit_cuts_the_list_and_says_how_many_more(self):
        for name in ("aaa", "bbb", "ccc"):
            self.index.add(name, {"0.1.0": {}})
        out, _ = self.run_search("--limit", "2")
        self.assertEqual(out.splitlines()[:2], ['aaa = "0.1.0"', 'bbb = "0.1.0"'])
        self.assertEqual(out.splitlines()[2], "... and 1 package more (use --limit N to see more)")
        out, _ = self.run_search("--limit", "1")
        self.assertIn("... and 2 packages more", out)

    def test_ten_are_shown_by_default(self):
        for n in range(12):
            self.index.add("pkg%c" % chr(ord("a") + n), {"0.1.0": {}})
        out, _ = self.run_search()
        self.assertEqual(len(out.splitlines()), 11)
        self.assertIn("... and 2 packages more", out)

    def test_limit_has_to_be_from_one_to_a_hundred(self):
        for bad in ("0", "101", "-1", "x"):
            with _cwd(self.dir):
                got, _, err = run_cargo_rattle("search", "--index", str(self.index.folder),
                                               "--limit", bad)
            self.assertEqual(got, 2, bad)
            self.assertIn("has to be a number from 1 to 100", err)
        self.run_search("--limit", "100")

    def test_nothing_found_says_so_on_stderr_and_succeeds(self):
        self.index.add("http", {"0.1.0": {}})
        out, err = self.run_search("zzz")
        self.assertEqual(out, "")
        self.assertIn('no package matches "zzz"', err)

    def test_an_empty_folder_index_finds_nothing(self):
        out, err = self.run_search()
        self.assertEqual(out, "")
        self.assertIn("no package matches anything", err)

    def test_a_package_file_that_is_not_valid_is_refused(self):
        self.index.add("http", {"0.1.0": {}})
        (self.index.folder / "packages" / "ht" / "http.json").write_text("nope\n")
        _, err = self.run_search(code=1)
        self.assertIn("index-invalid", err)

    def test_a_version_record_whose_vers_is_not_text_is_refused(self):
        path = self.index.folder / "packages" / "ht" / "http.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text('{"t":"version","vers":[],"url":"https://github.com/a/b/releases/'
                        'download/v0.1.0/http-0.1.0.zip","sha256":"%s","size":1,'
                        '"crates":["http"]}\n' % ("0" * 64), encoding="utf-8", newline="")
        _, err = self.run_search(code=1)
        self.assertIn("index-invalid", err)
        self.assertNotIn("Traceback", err)

    def test_a_description_has_its_control_characters_replaced(self):
        self.add("http", {"0.1.0": {}}, "bad \x1b[2J text")
        out, _ = self.run_search()
        self.assertNotIn("\x1b", out)
        self.assertIn("\ufffd", out)

    # --- a site

    def test_an_index_address_is_searched_through_search_json_above_index(self):
        body = json.dumps([listing("http", "0.1.1", "A parser")]).encode()
        out, _, asked = self.run_site(body, "parser")
        self.assertEqual(out, 'http = "0.1.1"    # A parser\n')
        self.assertEqual(asked, [("https://crates.openrattle.org/search.json",
                                  cargo_rattle.MOST_SEARCH, True)])

    def test_names_of_one_rank_are_in_name_order_whatever_the_file_says(self):
        body = json.dumps([listing("ccc"), listing("aaa"), listing("bbb")]).encode()
        out, _, _ = self.run_site(body)
        self.assertEqual([l.split(" ")[0] for l in out.splitlines()], ["aaa", "bbb", "ccc"])

    def test_an_index_at_the_top_of_a_site_has_its_search_json_beside_it(self):
        _, _, asked = self.run_site(b"[]", index="https://example.org/crates")
        self.assertEqual(asked[0][0], "https://example.org/crates/search.json")

    def test_a_site_without_search_json_is_refused_with_the_way_out(self):
        _, err, _ = self.run_site(None, code=1)
        self.assertIn("search-missing", err)
        self.assertIn("--index FOLDER", err)

    def test_a_search_json_that_is_not_a_list_or_not_json_is_refused(self):
        for body in (b"{}", b"nope", b"\xff"):
            _, err, _ = self.run_site(body, code=1)
            self.assertIn("search-invalid", err)

    def test_an_entry_of_the_wrong_form_is_refused(self):
        good = listing("http")
        for bad in (dict(good, name="Http"), dict(good, name="x" * 33), dict(good, version="1.0"),
                    dict(good, description=1), dict(good, yanked="no"), "http", {"name": "http"}):
            _, err, _ = self.run_site(json.dumps([good, bad]).encode(), code=1)
            self.assertIn("search-invalid", err)

    def test_search_json_text_is_cleaned_and_cut(self):
        body = json.dumps([listing("http", description="a\x1b[31mred" + "z" * 400)]).encode()
        out, _, _ = self.run_site(body)
        self.assertNotIn("\x1b", out)
        self.assertEqual(len(out.splitlines()[0].split("# ")[1]), cargo_rattle.MOST_TEXT)
        self.assertTrue(out.splitlines()[0].endswith("\u2026"))

    def test_a_search_json_over_the_most_is_refused_by_fetch(self):
        _, _, asked = self.run_site(b"[]")
        self.assertEqual(asked[0][1], 4 << 20)

    def test_an_address_that_is_not_https_is_refused(self):
        _, err = self.run_search(code=1, index="http://example.org/index/")
        self.assertIn("dl-scheme", err)

    # --- the pieces

    def test_search_address(self):
        f = cargo_rattle.search_address
        self.assertEqual(f("https://crates.openrattle.org/index/"),
                         "https://crates.openrattle.org/search.json")
        self.assertEqual(f("https://o.github.io/crates-index/index"),
                         "https://o.github.io/crates-index/search.json")
        self.assertEqual(f("https://example.org/"), "https://example.org/search.json")

    def test_text_that_the_terminal_cannot_show_becomes_a_question_mark(self):
        self.assertEqual(cargo_rattle._printable("caf\u00e9", "ascii"), "caf?")
        self.assertEqual(cargo_rattle._printable("caf\u00e9", None), "caf\u00e9")

    def test_the_default_index_is_the_sites(self):
        self.assertEqual(cargo_rattle.SEARCH_INDEX, "https://crates.openrattle.org/index/")


if __name__ == "__main__":
    unittest.main()
