# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle publish`, `yank` and `unyank`: the author's side of the
package index (rfcs/0554-package-index.md).

Each rule of the index that the entry could break has a test that a package which
breaks it is refused with its code and words, and a good package gives the exact
line. The index is a copy of tests/fixtures/index (see NOTE.txt there). No test
opens a network connection and none calls the real `gh`: `fetch` and `run_gh` are
replaced by fakes that record what they were asked.

Run: python3 -m unittest discover -s tests -v
"""

import base64
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import unittest
import urllib.request
import zipfile
from pathlib import Path

import test_cargo_rattle as base
from test_cargo_rattle import _cwd, make_package, run_cargo_rattle

cargo_rattle = base.cargo_rattle
FIXTURES = Path(__file__).resolve().parent / "fixtures"
REPO = Path(__file__).resolve().parents[3]
URL = "https://github.com/someone/%s/releases/download/v%s/%s-%s.zip"
ME = "1000002=me"  # an account that owns nothing in the fixture index
SOMEONE = "1000001=someone"  # the owner of http and ascii there


def url_of(name, version="0.1.0"):
    return URL % (name, version, name, version)


def sha_of(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def version_line(name, vers, path, *, url=None, crates=None, requires="{}", extra=""):
    """The line that the index must hold for the archive at `path`, written out by
    hand so that the test does not use the code that it tests."""
    data = Path(path).read_bytes()
    return ('{"t":"version","vers":"%s","url":"%s","sha256":"%s","size":%d,"crates":%s,'
            '"requires":%s%s}' % (vers, url or url_of(name, vers), hashlib.sha256(data).hexdigest(),
                                  len(data), json.dumps(crates or [name]), requires, extra))


class FakeGh:
    """Stands for `gh`: records each call, answers from a table of the GitHub API."""

    def __init__(self, index_files=None, login="me", ident=1000002):
        self.calls = []
        self.stdin = []
        self.snapshots = []
        self.index_files = index_files or {}
        self.login, self.ident = login, ident
        self.refs = []
        self.fail_on = None
        self.no_user = False

    def __call__(self, args, stdin=None):
        self.calls.append(list(args))
        self.stdin.append(stdin)
        self.snapshots.append(sys.stdout.getvalue() if hasattr(sys.stdout, "getvalue") else "")
        if self.fail_on and self.fail_on in " ".join(args):
            raise cargo_rattle.Refusal("gh-failed", "`gh` failed: boom")
        line = " ".join(args)
        if args == ["api", "user"]:
            if self.no_user:
                raise cargo_rattle.Refusal("gh-missing", "`gh` is not signed in")
            return json.dumps({"id": self.ident, "login": self.login})
        if line == "api -X POST repos/openrattleorg/crates-index/forks":
            return json.dumps({"full_name": "%s/crates-index" % self.login,
                               "owner": {"login": self.login}})
        if args[:2] == ["api", "repos/%s/crates-index" % self.login]:
            return "{}"
        if "git/ref/heads/main" in line:
            return "c0ffee\n"
        if "/contents/" in line and "-X" not in args:
            path = args[1].split("/contents/")[1].split("?")[0]
            if path not in self.index_files:
                raise cargo_rattle.Refusal("gh-failed", "`gh` failed: HTTP 404 Not Found")
            data = self.index_files[path]
            return json.dumps({"sha": "blob-" + path,
                               "content": base64.encodebytes(data).decode()})
        if "git/refs" in line:
            self.refs.append(args)
            return "{}"
        if args[:3] == ["api", "-X", "PUT"]:
            return "{}"
        if args[:2] == ["pr", "create"]:
            return "https://github.com/openrattleorg/crates-index/pull/3\n"
        raise AssertionError("unexpected gh call: %r" % args)


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.index = self.root / "index"
        shutil.copytree(FIXTURES / "index", self.index)
        self.gh = FakeGh()
        self.fetched = []
        self.served = {}
        self._run_gh, self._fetch = cargo_rattle.run_gh, cargo_rattle.fetch
        cargo_rattle.run_gh = self.gh
        cargo_rattle.fetch = self.fake_fetch
        self.addCleanup(self.restore)
        self.addCleanup(self.tmp.cleanup)

    def restore(self):
        cargo_rattle.run_gh, cargo_rattle.fetch = self._run_gh, self._fetch

    def fake_fetch(self, url, most, missing_ok=False):
        self.fetched.append(url)
        if url not in self.served:
            raise cargo_rattle.Refusal("dl-status", "%s answered 404" % url)
        return self.served[url]

    def snapshot(self, folder):
        return {str(p.relative_to(folder)): p.read_bytes()
                for p in sorted(Path(folder).rglob("*")) if p.is_file()}

    def package(self, name="parser", version="0.1.0", manifest=None, files=None):
        folder = self.root / ("pkg-" + name + version)
        make_package(folder, name=name, version=version, with_manifest=manifest is None)
        if manifest is not None:
            (folder / "Rattle.json").write_text(json.dumps(manifest), encoding="utf-8")
        for rel, text in (files or {}).items():
            path = folder / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return folder

    def publish(self, source, *argv, owner=ME, license="Apache-2.0", url="auto",
                index=None):
        """Run `cargo rattle publish`: in the package folder, or (for a .zip or a
        URL, which are given as the argument) in the test's own folder. Returns
        (code, out, err)."""
        source = str(source)
        is_folder = Path(source).is_dir()
        args = ["publish"] + ([] if is_folder else [source])
        args += ["--index", str(index or self.index)]
        if license:
            args += ["--license", license]
        if owner:
            args += ["--owner", owner]
        if url:
            args += ["--url", url if url != "auto" else url_of(*self.name_version(source))]
        with _cwd(source if is_folder else self.root):
            return run_cargo_rattle(*args, *argv)

    def name_version(self, source):
        if not Path(source).is_dir():
            return "parser", "0.1.0"
        manifest = json.loads((Path(source) / "Rattle.json").read_text(encoding="utf-8"))
        return manifest["name"], manifest["version"]

    def other_packages_allowed(self):
        """For the rules about `requires` that apply once crates.bzl takes it."""
        old = cargo_rattle.CRATES_BZL_TAKES_OTHER_PACKAGES
        cargo_rattle.CRATES_BZL_TAKES_OTHER_PACKAGES = True
        self.addCleanup(setattr, cargo_rattle, "CRATES_BZL_TAKES_OTHER_PACKAGES", old)

    def refused(self, result, code, *words):
        status, out, err = result
        self.assertEqual(status, 1, out + err)
        self.assertIn("refused (%s)" % code, err)
        for word in words:
            self.assertIn(word, err)
        return err


class BuilderVectors(unittest.TestCase):
    """The record builder passes the cases of the validator's own vectors."""

    def test_every_case_of_the_validators_build_vectors(self):
        cases = json.loads((FIXTURES / "index_build.json").read_text(encoding="utf-8"))
        self.assertGreaterEqual(len(cases), 30)
        for case in cases:
            with self.subTest(case["id"]):
                try:
                    manifest = (cargo_rattle.read_manifest(case["manifest_text"])
                                if "manifest_text" in case else case["manifest"])
                    record = cargo_rattle.build_version(manifest, **case["args"])
                    got = {"line": cargo_rattle.dumps_record(record) + "\n"}
                except cargo_rattle.Refusal as refusal:
                    got = {"status": "refuse", "code": refusal.code}
                self.assertEqual(got, case["expect"])


class PublishGood(Case):
    def test_a_new_package_gives_its_owner_line_and_its_version_line_exactly(self):
        folder = self.package()
        before = self.snapshot(self.index)
        status, out, err = self.publish(folder)
        self.assertEqual(status, 0, out + err)
        archive = folder / "parser-0.1.0.zip"
        # make_package names its package `parser`; use that.
        self.assertTrue(archive.exists(), out)
        lines = [l for l in out.splitlines() if l.startswith("{")]
        self.assertEqual(lines, [
            '{"t":"owners","github":[{"id":1000002,"login":"me"}]}',
            version_line("parser", "0.1.0", archive, requires="{}",
                         extra=',"license":"Apache-2.0"')])
        self.assertIn("packages/pa/parser.json (a new file)", out)
        self.assertIn("Nothing was sent.", out)
        self.assertEqual(self.snapshot(self.index), before)  # the index folder is only read
        self.assertEqual(self.gh.calls, [])  # `--owner` was given: gh was not asked
        self.assertEqual(self.fetched, [])  # nothing was downloaded

    def test_a_new_version_of_a_package_you_own_is_one_line_at_the_end(self):
        folder = self.package(name="http", version="0.2.0")
        status, out, err = self.publish(folder, "--description", "An HTTP/1.1 parser",
                                        "--repository", "https://github.com/someone/http",
                                        owner=SOMEONE)
        self.assertEqual(status, 0, out + err)
        lines = [l for l in out.splitlines() if l.startswith("{")]
        archive = folder / "http-0.2.0.zip"
        self.assertEqual(lines, [version_line(
            "http", "0.2.0", archive,
            extra=',"description":"An HTTP/1.1 parser","license":"Apache-2.0",'
                  '"repository":"https://github.com/someone/http"')])
        self.assertIn("you (someone) are an owner of http", out)
        self.assertIn("packages/ht/http.json. Add this line", out)

    def test_license_description_and_repository_come_from_rattle_toml(self):
        folder = self.package(files={"rattle.toml": (
            '[package]\nname = "parser"\nversion = "0.1.0"\nlicense = "MIT OR Apache-2.0"\n'
            'description = "A parser"\nrepository = "https://github.com/someone/parser"\n')})
        status, out, err = self.publish(folder, license=None, url=None)
        self.assertEqual(status, 0, out + err)
        self.assertIn(url_of("parser"), out)  # the release asset of the repository
        self.assertIn('"description":"A parser","license":"MIT OR Apache-2.0",'
                      '"repository":"https://github.com/someone/parser"}', out)

    def test_the_hash_does_not_change_when_the_folder_does_not(self):
        folder = self.package()
        with _cwd(folder):
            self.assertEqual(run_cargo_rattle("pack")[0], 0)
            first = sha_of(folder / "parser-0.1.0.zip")
            self.assertEqual(run_cargo_rattle("pack")[0], 0)
        self.assertEqual(sha_of(folder / "parser-0.1.0.zip"), first)
        # Two packings in one second would agree anyway: the manifest's own time is fixed.
        with zipfile.ZipFile(folder / "parser-0.1.0.zip") as z:
            self.assertEqual(z.getinfo("parser-0.1.0/Rattle.json").date_time,
                             (1980, 1, 1, 0, 0, 0))

    def test_an_archive_that_pack_made_can_be_given_as_it_is(self):
        folder = self.package()
        with _cwd(folder):
            run_cargo_rattle("pack")
        status, out, err = self.publish(folder / "parser-0.1.0.zip")
        self.assertEqual(status, 0, out + err)
        self.assertIn(sha_of(folder / "parser-0.1.0.zip"), out)

    def test_the_archive_at_a_url_is_downloaded_and_is_the_url_of_the_entry(self):
        folder = self.package()
        with _cwd(folder):
            run_cargo_rattle("pack")
        url = url_of("parser")
        self.served[url] = (folder / "parser-0.1.0.zip").read_bytes()
        status, out, err = self.publish(url, license="Apache-2.0", url=None)
        self.assertEqual(status, 0, out + err)
        self.assertEqual(self.fetched, [url])
        self.assertIn('"url":"%s"' % url, out)
        self.assertIn("the url serves this archive (it was downloaded from there)", out)

    def test_requires_that_exist_and_are_not_yanked_pass_once_crates_bzl_takes_them(self):
        self.other_packages_allowed()
        folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                        "crates": {"parser": {"path": "."}},
                                        "requires": {"ascii": "0.2.0"}})
        status, out, err = self.publish(folder)
        self.assertEqual(status, 0, out + err)
        self.assertIn('"requires":{"ascii":"0.2.0"}', out)
        self.assertIn("every `requires` exists in the index and is not yanked", out)
        self.assertNotIn("does not take yet", out)

    def test_requires_is_refused_while_crates_bzl_refuses_it(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                        "crates": {"parser": {"path": "."}},
                                        "requires": {"ascii": "0.2.0"}})
        before = self.snapshot(self.index)
        self.refused(self.publish(folder), "requires-unsupported", "step 3", "Take `requires` out")
        self.assertEqual(self.snapshot(self.index), before)

    def test_a_dep_on_a_crate_of_another_package_is_refused_while_crates_bzl_refuses_it(self):
        for key in ("deps", "test_deps"):
            with self.subTest(key):
                folder = self.package(manifest={"name": "parser", "version": "0.1.0", "crates": {
                    "parser": {"path": ".", key: ["std", "http"]}}})
                self.refused(self.publish(folder), "deps-other-package", key, '"http"', "step 3")

    def test_deps_on_the_library_and_on_the_packages_own_crates_pass(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1.0", "crates": {
            "parser": {"path": ".", "deps": ["std", "core"]},
            "parser_more": {"path": "more", "deps": ["std", "parser"]}}})
        status, out, err = self.publish(folder)
        self.assertEqual(status, 0, out + err)

    def test_several_crates_are_listed_sorted(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1.0", "crates": {
            "parser_testing": {"path": "t"}, "parser": {"path": "."}}})
        status, out, err = self.publish(folder)
        self.assertEqual(status, 0, out + err)
        self.assertIn('"crates":["parser","parser_testing"]', out)

    def test_a_name_one_edit_from_another_is_a_note_not_a_refusal(self):
        folder = self.package(name="htto")
        status, out, err = self.publish(folder)
        self.assertEqual(status, 0, out + err)
        self.assertIn("one edit from \"http\"", out)
        self.assertIn("a maintainer decides", out)

    def test_ownership_is_not_checked_without_an_id_but_it_says_so(self):
        folder = self.package(name="http", version="0.3.0")
        self.gh.no_user = True
        status, out, err = self.publish(folder, owner=None)
        self.assertEqual(status, 0, out + err)
        self.assertIn("ownership of http is not checked here", out)
        self.assertEqual(self.gh.calls, [["api", "user"]])  # a read, and only that

    def test_the_id_comes_from_gh_when_no_owner_is_given(self):
        folder = self.package(name="http", version="0.3.0")
        self.gh.login, self.gh.ident = "someone", 1000001
        status, out, err = self.publish(folder, owner=None)
        self.assertEqual(status, 0, out + err)
        self.assertIn("you (someone) are an owner of http", out)


class PublishRefuses(Case):
    """One package for each rule of the index, refused with the validator's code."""

    def test_a_missing_license(self):
        status, out, err = self.publish(self.package(), license=None)
        self.assertEqual(status, 1)
        self.assertIn("needs a license", err)

    def test_a_package_table_that_is_not_a_table_is_refused(self):
        folder = self.package()
        (folder / "rattle.toml").write_text("package = 5\n", encoding="utf-8")
        status, out, err = self.publish(folder, license=None, url=None)
        self.assertEqual(status, 1)
        self.assertIn("`package` of", err)
        self.assertNotIn("Traceback", err)

    def test_a_setting_that_is_not_text_is_refused(self):
        for key in ("license", "description", "repository"):
            with self.subTest(key=key):
                folder = self.package(name="parser" + key)
                (folder / "rattle.toml").write_text("[package]\n%s = 5\n" % key, encoding="utf-8")
                status, out, err = self.publish(folder, license=None, url=None)
                self.assertEqual(status, 1)
                self.assertIn("`package.%s` of" % key, err)
                self.assertNotIn("Traceback", err)

    def test_a_license_that_is_not_an_spdx_expression(self):
        self.refused(self.publish(self.package(), license="Apache 2.0"), "license-form")
        self.refused(self.publish(self.package(), license="MIT OR"), "license-form")
        self.refused(self.publish(self.package(), license=" MIT"), "license-form")

    def test_a_name_that_is_too_short(self):
        self.refused(self.publish(self.package(name="ab")), "manifest-name", "3 to 32")

    def test_a_name_that_is_too_long(self):
        self.refused(self.publish(self.package(name="a" * 33)), "manifest-name")

    def test_a_reserved_name(self):
        for name in ("cargo", "rattle", "core", "std", "antt"):
            with self.subTest(name):
                self.refused(self.publish(self.package(name=name)), "name-reserved")

    def test_a_windows_device_name(self):
        self.refused(self.publish(self.package(name="aux")), "name-reserved")

    def test_a_name_that_reads_like_another_name(self):
        for other in ("hello", "modem"):
            path = self.index / "packages" / other[:2] / (other + ".json")
            path.parent.mkdir(exist_ok=True)
            path.write_bytes((self.index / "packages/ht/http.json").read_bytes())
        self.refused(self.publish(self.package(name="he1lo")), "name-confusable", "hello")
        self.refused(self.publish(self.package(name="rnodem")), "name-confusable", "modem")

    def test_a_version_that_is_in_the_index_already(self):
        self.refused(self.publish(self.package(name="http", version="0.1.1"), owner=SOMEONE),
                     "version-duplicate", "never changes")

    def test_a_package_that_is_not_yours(self):
        self.refused(self.publish(self.package(name="http", version="0.3.0")),
                     "owner-author", "owners are someone")

    def test_a_new_name_without_an_account(self):
        self.gh.no_user = True
        err = self.refused(self.publish(self.package(), owner=None), "owner-author",
                           "gh auth login")
        self.assertIn("--owner", err)

    def test_a_host_that_hosts_txt_does_not_list(self):
        folder = self.package()
        self.refused(self.publish(folder, url="https://gitlab.com/x/parser-0.1.0.zip"),
                     "url-host", "gitlab.com", "github.com")

    def test_an_index_without_hosts_txt(self):
        (self.index / "hosts.txt").unlink()
        self.refused(self.publish(self.package()), "hosts-invalid", "no hosts.txt")

    def test_a_hosts_txt_that_is_malformed(self):
        (self.index / "hosts.txt").write_bytes(b"GitHub.com\n")
        self.refused(self.publish(self.package()), "hosts-invalid", "line 1")

    def test_urls_that_have_more_than_one_spelling(self):
        for url, why in (
                ("http://github.com/a/b.zip", "https://"),
                ("https://GitHub.com/a/b.zip", "lowercase"),
                ("https://github.com:443/a/b.zip", "no port"),
                ("https://github.com/a/b.zip?x=1", "query"),
                ("https://github.com/a/b.zip#f", "fragment"),
                ("https://user@github.com/a/b.zip", "user name"),
                ("https://github.com/a/%2e%2e/b.zip", "upper case hex"),
                ("https://github.com/a/%2E%2E/b.zip", "escape"),
                ("https://github.com/a//b.zip", "empty"),
                ("https://github.com/a/../b.zip", "`..`"),
                ("https://github.com/a/%2F/b.zip", "escape"),
                ("https://github.com/a/%2B/b.zip", None)):  # %2B is fine: not unreserved
            with self.subTest(url):
                status, out, err = self.publish(self.package(), url=url)
                if why is None:
                    self.assertEqual(status, 0, err)
                else:
                    self.refused((status, out, err), "url-form", why)

    def test_a_url_with_a_port_is_refused_before_the_host_is_looked_at(self):
        self.refused(self.publish(self.package(), url="https://evil.example:8443/a.zip"),
                     "url-form")

    def test_an_archive_url_has_to_be_https(self):
        status, out, err = self.publish("http://github.com/x/parser-0.1.0.zip", url=None)
        self.assertEqual(status, 1)
        self.assertIn("https://", err)

    def test_a_repository_that_is_not_a_plain_https_url(self):
        self.refused(self.publish(self.package(), "--repository", "http://x.example/r"),
                     "url-form", "repository")

    def test_a_description_with_a_hidden_character(self):
        for text in ("a\u202eb", "a\u00a0b", "a\u200bb", "a\nb", "a\u2800b", " padded",
                     "padded ", "x" * 281):
            with self.subTest(repr(text)):
                self.refused(self.publish(self.package(), "--description", text), "text-form")

    def test_a_crate_that_is_not_named_after_the_package(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                        "crates": {"other": {"path": "."}}})
        self.refused(self.publish(folder), "crates-form", "parser_")

    def test_a_requirement_the_index_does_not_have(self):
        self.other_packages_allowed()
        for requires, what in (({"nothere": "0.1.0"}, "nothere"), ({"ascii": "9.9.9"}, "9.9.9")):
            with self.subTest(requires):
                folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                                "crates": {"parser": {}}, "requires": requires})
                self.refused(self.publish(folder), "requires-unknown", what)

    def test_a_requirement_on_a_yanked_version(self):
        self.other_packages_allowed()
        folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                        "crates": {"parser": {}}, "requires": {"http": "0.1.0"}})
        self.refused(self.publish(folder), "requires-yanked", "0.1.0")

    def test_requires_in_a_wrong_form(self):
        for requires in ({"ascii": "latest"}, {"parser": "0.1.0"}, {"b" * 3: "1.0"},
                         {"x%d" % i: "0.1.0" for i in range(33)}):
            with self.subTest(list(requires)[:1]):
                folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                                "crates": {"parser": {}}, "requires": requires})
                self.refused(self.publish(folder), "requires-form")

    def test_a_manifest_key_that_crates_bzl_does_not_take(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                        "crates": {"parser": {}}, "packages": {}})
        self.refused(self.publish(folder), "manifest-form", "packages")

    def test_a_version_without_three_numbers(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1",
                                        "crates": {"parser": {}}})
        self.refused(self.publish(folder), "vers-form")

    def test_a_bad_commit_hint(self):
        folder = self.package(manifest={"name": "parser", "version": "0.1.0",
                                        "crates": {"parser": {}}, "rattle": "main"})
        self.refused(self.publish(folder), "rattle-form")

    def test_a_bad_owner_flag(self):
        self.refused(self.publish(self.package(), owner="someone"), "owners-form", "ID=LOGIN")

    def test_no_url_at_all(self):
        status, out, err = self.publish(self.package(), url=None)
        self.assertEqual(status, 1)
        self.assertIn("--url", err)

    def test_an_index_over_plain_http(self):
        self.refused(self.publish(self.package(), index="http://example.com/"), "dl-scheme")

    def test_an_index_package_file_that_is_not_valid(self):
        (self.index / "packages/ht/http.json").write_bytes(b'{"t":"owners"\n')
        self.refused(self.publish(self.package(name="http", version="0.3.0"), owner=SOMEONE),
                     "index-invalid", "packages/ht/http.json line 1")


class ArchiveRules(Case):
    """V5: the names in the archive. Archives are written by hand, since `pack`
    never writes some of these."""

    def archive(self, entries, name="parser", version="0.1.0", manifest=True, top=None):
        top = top or "%s-%s" % (name, version)
        path = self.root / ("hand-%s-%d.zip" % (name, len(list(self.root.iterdir()))))
        with zipfile.ZipFile(path, "w") as z:
            if manifest:
                z.writestr("%s/Rattle.json" % top, json.dumps({
                    "name": name, "version": version, "crates": {name: {"path": "."}}}))
            for entry in entries:
                if isinstance(entry, zipfile.ZipInfo):
                    z.writestr(entry, "x")
                else:
                    z.writestr(entry, "x")
        return path

    def check(self, entries, code, **kw):
        self.refused(self.publish(self.archive(entries, **kw)), code)

    def test_a_good_hand_made_archive(self):
        status, out, err = self.publish(self.archive(["parser-0.1.0/src/lib.rt"]))
        self.assertEqual(status, 0, out + err)

    def test_a_name_that_windows_opens_as_a_device(self):
        for name in ("con", "CON.txt", "nul", "com1.rt", "con .txt", "conin$", "src/lpt9"):
            with self.subTest(name):
                self.check(["parser-0.1.0/" + name], "zip-name-windows")

    def test_characters_windows_does_not_have(self):
        for name in ("a:b", "a?b", "a*b", 'a"b', "a<b", "a|b", " lead"):
            with self.subTest(name):
                self.check(["parser-0.1.0/" + name], "zip-name-windows")

    def test_names_that_bazel_reads_as_build_files(self):
        for name in ("BUILD", "sub/Build.Bazel", "MODULE.bazel", "REPO.bazel",
                     "WORKSPACE", "workspace.bazel", "x/rules.bzl"):
            with self.subTest(name):
                self.check(["parser-0.1.0/" + name], "zip-name-bazel")

    def test_a_name_with_dot_dot_or_a_slash_or_a_backslash(self):
        self.check(["parser-0.1.0/../x"], "zip-name-dots")
        self.check(["/parser-0.1.0/x"], "zip-name-absolute")
        # (ZipInfo turns a backslash into a slash on Windows, so set the name after.)
        info = zipfile.ZipInfo("parser-0.1.0/a-b")
        info.filename = "parser-0.1.0/a\\b"
        self.check([info], "zip-name-backslash")
        self.check(["parser-0.1.0/trailing."], "zip-name-dots")
        self.check(["parser-0.1.0//x"], "zip-name-dots")

    def test_non_ascii_names(self):
        self.check(["parser-0.1.0/caf\u00e9.rt"], "zip-name-form")

    def test_names_that_are_too_long_or_too_deep(self):
        self.check(["parser-0.1.0/" + "a" * 65], "zip-name-form")
        self.check(["parser-0.1.0/" + "/".join(["d%d" % i for i in range(60)]) + "/f"],
                   "zip-name-form")  # over 200 bytes in all
        self.check(["parser-0.1.0/" + "/".join("d" * 1 for _ in range(17)) + "/f"],
                   "zip-name-depth")
        status, out, err = self.publish(self.archive(
            ["parser-0.1.0/" + "/".join("d" * 1 for _ in range(16)) + "/f"]))
        self.assertEqual(status, 0, err)  # 16 folders is the limit

    def test_two_entries_of_one_name_if_case_is_ignored(self):
        self.check(["parser-0.1.0/a.rt", "parser-0.1.0/A.rt"], "zip-name-duplicate")

    def test_a_file_that_is_also_a_folder(self):
        self.check(["parser-0.1.0/a", "parser-0.1.0/a/b"], "zip-name-conflict")

    def test_a_symbolic_link(self):
        info = zipfile.ZipInfo("parser-0.1.0/link")
        info.external_attr = (0o120777) << 16
        self.check([info], "zip-symlink")

    def test_an_archive_with_two_top_folders(self):
        self.check(["other-0.1.0/x"], "zip-name-prefix")

    def test_an_archive_without_a_manifest(self):
        self.check(["parser-0.1.0/src/lib.rt"], "manifest-missing", manifest=False)

    def test_a_manifest_for_another_name_or_version_than_the_folder(self):
        path = self.root / "mismatch.zip"
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("parser-0.1.0/Rattle.json", json.dumps(
                {"name": "parser", "version": "0.2.0", "crates": {"parser": {}}}))
        self.refused(self.publish(path), "manifest-identity")

    def test_a_manifest_with_a_key_twice(self):
        path = self.root / "dup.zip"
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("parser-0.1.0/Rattle.json",
                       '{"name":"parser","name":"evil","version":"0.1.0","crates":{"parser":{}}}')
        self.refused(self.publish(path), "json-duplicate-key")

    def test_a_file_that_is_not_a_zip(self):
        path = self.root / "not.zip"
        path.write_bytes(b"not a zip at all")
        self.refused(self.publish(path), "zip-bad")

    def test_a_file_that_is_not_named_zip(self):
        path = self.root / "archive.tar"
        path.write_bytes(b"x")
        status, out, err = self.publish(path)
        self.assertEqual(status, 1)
        self.assertIn(".zip", err)

    def test_an_archive_that_is_too_big_to_hold_in_the_index(self):
        path = self.archive(["parser-0.1.0/a.rt"])
        old = cargo_rattle.MOST_BYTES
        cargo_rattle.MOST_BYTES = path.stat().st_size - 1
        self.addCleanup(setattr, cargo_rattle, "MOST_BYTES", old)
        status, out, err = self.publish(path)
        self.assertEqual(status, 1)
        self.assertIn("a package can have", err)

    def test_the_size_that_the_index_allows(self):
        self.assertEqual(cargo_rattle.MOST_BYTES, 32 << 20)
        for size, ok in ((21, False), (22, True), (32 << 20, True), ((32 << 20) + 1, False)):
            with self.subTest(size):
                try:
                    cargo_rattle.build_version(
                        {"name": "parser", "version": "0.1.0", "crates": {"parser": {}}},
                        url=url_of("parser"), sha256="0" * 64, size=size, license="MIT")
                    self.assertTrue(ok)
                except cargo_rattle.Refusal as refusal:
                    self.assertFalse(ok)
                    self.assertEqual(refusal.code, "size-range")


class Submit(Case):
    """`--submit` is the only thing that sends, and it says what it will do first."""

    def test_nothing_is_sent_without_submit(self):
        folder = self.package()
        self.publish(folder)
        self.assertEqual(self.gh.calls, [])
        self.assertEqual(self.fetched, [])

    def test_a_publish_with_submit_does_these_calls_in_this_order(self):
        folder = self.package(name="http", version="0.2.0")
        with _cwd(folder):
            run_cargo_rattle("pack")
        archive = folder / "http-0.2.0.zip"
        url = url_of("http", "0.2.0")
        self.served[url] = archive.read_bytes()
        old = (self.index / "packages/ht/http.json").read_bytes()
        self.gh.index_files["packages/ht/http.json"] = old
        status, out, err = self.publish(folder, "--submit", owner=SOMEONE)
        self.assertEqual(status, 0, out + err)
        self.assertEqual(self.fetched, [url])  # the url was asked to serve the same bytes
        self.assertIn("the url serves this archive (same sha256)", out)
        calls = [" ".join(c) for c in self.gh.calls]
        self.assertEqual([c.split(" --")[0].split(" repos/")[0] for c in calls], [
            "api -X POST", "api", "api", "api", "api -X POST", "api -X PUT", "pr create"])
        # What it will do is on the screen before the first call to gh.
        self.assertIn("--submit: now, with your own GitHub login", self.gh.snapshots[0])
        self.assertIn("1. fork openrattleorg/crates-index", self.gh.snapshots[0])
        self.assertIn("4. open a pull request", self.gh.snapshots[0])
        # The file that is written is the old one, with the new line at its end.
        put = json.loads(self.gh.stdin[5])
        self.assertEqual(put["branch"], "add-http-0-2-0")
        self.assertEqual(put["sha"], "blob-packages/ht/http.json")
        written = base64.b64decode(put["content"])
        line = version_line("http", "0.2.0", archive, url=url,
                            extra=',"license":"Apache-2.0"')
        self.assertEqual(written, old + line.encode() + b"\n")
        self.assertIn("repos/me/crates-index/contents/packages/ht/http.json", calls[5])
        self.assertEqual(self.gh.refs[0][-3:], ["ref=refs/heads/add-http-0-2-0", "-f", "sha=c0ffee"])
        pr = self.gh.calls[6]
        self.assertEqual(pr[pr.index("--repo") + 1], "openrattleorg/crates-index")
        self.assertEqual(pr[pr.index("--head") + 1], "me:add-http-0-2-0")
        self.assertEqual(pr[pr.index("--title") + 1], "Add http 0.2.0")
        self.assertIn(line, self.gh.stdin[6])
        self.assertIn("pull request: https://github.com/openrattleorg/crates-index/pull/3", out)

    def test_a_new_package_is_written_without_a_sha(self):
        folder = self.package()
        with _cwd(folder):
            run_cargo_rattle("pack")
        self.served[url_of("parser")] = (folder / "parser-0.1.0.zip").read_bytes()
        status, out, err = self.publish(folder, "--submit")
        self.assertEqual(status, 0, out + err)
        put = json.loads(self.gh.stdin[[c[:3] for c in self.gh.calls].index(["api", "-X", "PUT"])])
        self.assertNotIn("sha", put)
        written = base64.b64decode(put["content"]).decode()
        self.assertEqual(written.count("\n"), 2)
        self.assertTrue(written.startswith('{"t":"owners"'))

    def test_a_url_that_serves_other_bytes_stops_before_gh_is_called(self):
        folder = self.package()
        self.served[url_of("parser")] = b"some other file"
        err = self.refused(self.publish(folder, "--submit"), "dl-hash", "upload this archive")
        self.assertEqual(self.gh.calls, [])
        self.assertIn(hashlib.sha256(b"some other file").hexdigest(), err)

    def test_a_url_that_serves_nothing_stops_before_gh_is_called(self):
        self.refused(self.publish(self.package(), "--submit"), "dl-status")
        self.assertEqual(self.gh.calls, [])

    def test_an_index_that_moved_is_never_overwritten(self):
        folder = self.package(name="http", version="0.2.0")
        with _cwd(folder):
            run_cargo_rattle("pack")
        self.served[url_of("http", "0.2.0")] = (folder / "http-0.2.0.zip").read_bytes()
        old = (self.index / "packages/ht/http.json").read_bytes()
        self.gh.index_files["packages/ht/http.json"] = old + b'{"t":"yank","vers":"0.1.1","reason":"x"}\n'
        self.refused(self.publish(folder, "--submit", owner=SOMEONE), "index-moved")
        self.assertEqual(self.gh.refs, [])
        self.assertFalse(any(c[:3] == ["api", "-X", "PUT"] for c in self.gh.calls))

    def test_a_failure_of_gh_is_a_refusal_with_its_words(self):
        folder = self.package()
        with _cwd(folder):
            run_cargo_rattle("pack")
        self.served[url_of("parser")] = (folder / "parser-0.1.0.zip").read_bytes()
        self.gh.fail_on = "pr create"
        self.refused(self.publish(folder, "--submit"), "gh-failed", "boom")

    def test_a_missing_gh_says_how_to_install_it(self):
        def missing(args, stdin=None):
            raise cargo_rattle.Refusal("gh-missing", "the GitHub command line, `gh`, is not on PATH")
        cargo_rattle.run_gh = missing
        folder = self.package()
        with _cwd(folder):
            run_cargo_rattle("pack")
        self.served[url_of("parser")] = (folder / "parser-0.1.0.zip").read_bytes()
        self.refused(self.publish(folder, "--submit"), "gh-missing", "`gh`")

    def test_yank_with_submit(self):
        self.gh.index_files["packages/ht/http.json"] = (self.index / "packages/ht/http.json").read_bytes()
        with _cwd(self.root):
            status, out, err = run_cargo_rattle(
                "yank", "http", "0.1.1", "bad contract", "--index", str(self.index),
                "--owner", SOMEONE, "--submit")
        self.assertEqual(status, 0, out + err)
        index = [c[:3] for c in self.gh.calls].index(["api", "-X", "PUT"])
        put = json.loads(self.gh.stdin[index])
        old = (self.index / "packages/ht/http.json").read_bytes()
        self.assertEqual(base64.b64decode(put["content"]),
                         old + b'{"t":"yank","vers":"0.1.1","reason":"bad contract"}\n')
        self.assertEqual(put["branch"], "yank-http-0-1-1")
        pr = self.gh.calls[-1]
        self.assertEqual(pr[pr.index("--title") + 1], "Yank http 0.1.1")


class Yank(Case):
    def yank(self, *argv, owner=SOMEONE):
        args = ["--index", str(self.index)] + (["--owner", owner] if owner else [])
        with _cwd(self.root):
            return run_cargo_rattle(*argv, *args)

    def test_a_yank_is_one_line_with_its_reason(self):
        status, out, err = self.yank("yank", "http", "0.1.1", "unsound contract of Request::parse")
        self.assertEqual(status, 0, out + err)
        lines = [l for l in out.splitlines() if l.startswith("{")]
        self.assertEqual(lines, ['{"t":"yank","vers":"0.1.1","reason":"unsound contract of Request::parse"}'])
        self.assertIn("packages/ht/http.json. Add this line", out)
        self.assertIn("go on building", out)
        self.assertEqual(self.gh.calls, [])

    def test_undoing_a_yank_is_one_line_without_a_reason(self):
        for argv in (("yank", "http", "0.1.0", "--undo"), ("unyank", "http", "0.1.0")):
            with self.subTest(argv):
                status, out, err = self.yank(*argv)
                self.assertEqual(status, 0, out + err)
                self.assertIn('\n{"t":"unyank","vers":"0.1.0"}\n', out)

    def test_a_yank_needs_a_reason_and_an_undo_has_none(self):
        status, out, err = self.yank("yank", "http", "0.1.1")
        self.assertEqual(status, 1)
        self.assertIn("needs a reason", err)
        status, out, err = self.yank("yank", "http", "0.1.0", "why", "--undo")
        self.assertEqual(status, 1)
        self.assertIn("no reason", err)

    def test_a_reason_with_a_hidden_character_or_too_long(self):
        for reason in ("a\u202eb", "x" * 281, " x"):
            with self.subTest(repr(reason)):
                self.refused(self.yank("yank", "http", "0.1.1", reason), "text-form")

    def test_a_yank_of_a_yanked_version_and_an_undo_of_one_that_is_not(self):
        self.refused(self.yank("yank", "http", "0.1.0", "again"), "yank-state", "yanked already")
        self.refused(self.yank("unyank", "http", "0.1.1"), "yank-state", "nothing to undo")

    def test_a_version_or_package_that_the_index_does_not_have(self):
        self.refused(self.yank("yank", "http", "9.9.9", "x"), "yank-unknown", "0.1.0, 0.1.1")
        self.refused(self.yank("yank", "nothere", "0.1.0", "x"), "yank-unknown", "no package")

    def test_a_version_in_a_wrong_form(self):
        self.refused(self.yank("yank", "http", "0.1", "x"), "vers-form")

    def test_only_an_owner_may_yank(self):
        self.refused(self.yank("yank", "http", "0.1.1", "x", owner=ME), "owner-author")

    def test_without_an_account_it_says_that_the_bot_checks(self):
        self.gh.no_user = True
        status, out, err = self.yank("yank", "http", "0.1.1", "x", owner=None)
        self.assertEqual(status, 0, out + err)
        self.assertIn("ownership of http is not checked here", out)


class Network(unittest.TestCase):
    def test_fetch_takes_only_https(self):
        for url in ("http://github.com/x", "file:///etc/passwd", "ftp://x/y"):
            with self.assertRaises(cargo_rattle.Refusal) as caught:
                cargo_rattle.fetch(url, 10)
            self.assertEqual(caught.exception.code, "dl-scheme")

    def test_a_redirect_away_from_https_is_refused_and_there_are_few(self):
        handler = cargo_rattle._Redirects()
        request = urllib.request.Request("https://github.com/x")
        with self.assertRaises(cargo_rattle.Refusal) as caught:
            handler.redirect_request(request, None, 302, "Found", {}, "http://evil.example/x")
        self.assertEqual(caught.exception.code, "dl-scheme")
        self.assertEqual(cargo_rattle._Redirects.max_redirections, 3)

    def test_an_index_by_address_is_read_with_fetch(self):
        asked = []
        old = cargo_rattle.fetch
        cargo_rattle.fetch = lambda url, most, missing_ok=False: asked.append(
            (url, missing_ok)) or None
        self.addCleanup(setattr, cargo_rattle, "fetch", old)
        index = cargo_rattle.IndexSource("https://crates.openrattle.org/index")
        self.assertIsNone(index.read("packages/ht/http.json"))
        self.assertEqual(asked, [("https://crates.openrattle.org/index/packages/ht/http.json", True)])
        self.assertIsNone(index.names())

    def test_the_default_index_is_the_repository_main(self):
        self.assertEqual(cargo_rattle.INDEX, "https://raw.githubusercontent.com/"
                         "openrattleorg/crates-index/main/")


@unittest.skipUnless((REPO / ".github/scripts/crate_index.py").exists(),
                     "the validator is not in this tree")
class AgainstTheValidator(Case):
    """What `cargo rattle` prints is accepted by the validator of this repository
    (`crate_index.py check`), which is what the index's bot runs."""

    def validate(self, plan_path, new_bytes, author, login, new_name):
        new = self.root / "new-index"
        shutil.copytree(self.index, new)
        target = new / plan_path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(new_bytes)
        command = [sys.executable, "-B", str(REPO / ".github/scripts/crate_index.py"), "check",
                   str(self.index), str(new), "--author", str(author), "--author-login", login]
        if new_name:
            command += ["--recent-new-names", "0"]
        done = subprocess.run(command, capture_output=True, text=True)
        return done.returncode, done.stdout + done.stderr

    def entry(self, out):
        return "".join(l + "\n" for l in out.splitlines() if l.startswith("{")).encode()

    def test_a_new_package(self):
        folder = self.package()
        status, out, err = self.publish(folder)
        self.assertEqual(status, 0, err)
        code, said = self.validate("packages/pa/parser.json", self.entry(out), 1000002, "me", True)
        self.assertEqual(code, 0, said)

    def test_a_new_version(self):
        folder = self.package(name="http", version="0.2.0")
        status, out, err = self.publish(folder, owner=SOMEONE)
        self.assertEqual(status, 0, err)
        old = (self.index / "packages/ht/http.json").read_bytes()
        code, said = self.validate("packages/ht/http.json", old + self.entry(out), 1000001,
                                   "someone", False)
        self.assertEqual(code, 0, said)

    def test_a_yank_and_an_unyank(self):
        old = (self.index / "packages/ht/http.json").read_bytes()
        for argv in (("yank", "http", "0.1.1", "a reason"), ("unyank", "http", "0.1.0")):
            with self.subTest(argv):
                with _cwd(self.root):
                    status, out, err = run_cargo_rattle(*argv, "--index", str(self.index),
                                                         "--owner", SOMEONE)
                self.assertEqual(status, 0, err)
                shutil.rmtree(self.root / "new-index", ignore_errors=True)
                code, said = self.validate("packages/ht/http.json", old + self.entry(out),
                                           1000001, "someone", False)
                self.assertEqual(code, 0, said)


if __name__ == "__main__":
    unittest.main()
