# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle add --git` and what the other commands do with its entry. Each
repository is made here and read through a file:/// address, so no test opens a connection.

Run: python3 -m unittest discover -s tests -v
"""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, cargo_rattle, make_package, run_cargo_rattle


@unittest.skipUnless(shutil.which("git"), "git is not here")
class GitTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name).resolve()
        self.repo = self.dir / "repo"
        self.prog = self.dir / "prog"
        self.prog.mkdir()
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.url = self.repo.as_uri()

    def git(self, *args):
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                   GIT_AUTHOR_NAME="a", GIT_AUTHOR_EMAIL="a@example.org",
                   GIT_COMMITTER_NAME="a", GIT_COMMITTER_EMAIL="a@example.org")
        return subprocess.run(["git", "-c", "core.autocrlf=false", *args], cwd=self.repo, env=env, check=True,
                              capture_output=True, text=True).stdout.strip()

    def commit(self, text="c"):
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", text)
        return self.git("rev-parse", "HEAD")

    def tiny(self, version="0.1.0", folder="."):
        make_package(self.repo / folder, name="tiny", version=version)
        return self.commit(version)

    def rattle(self, *argv, code=0):
        with _cwd(self.prog):
            got, out, err = run_cargo_rattle(*argv)
        self.assertEqual(got, code, out + err)
        return out, err

    def add(self, *argv, code=0):
        return self.rattle("add", "--git", self.url, *argv, code=code)

    def entries(self):
        return json.loads((self.prog / "Rattle.json").read_text())["packages"]

    def refused(self, words, *argv):
        _, err = self.add(*argv, code=1)
        self.assertIn(words, err)
        self.assertFalse((self.prog / "Rattle.json").exists())
        return err

    # --- which commit

    def test_the_entry_has_the_commit_and_the_sha256_of_what_pack_makes(self):
        commit = self.tiny()
        out, _ = self.add()
        self.assertIn("added tiny 0.1.0 (%s#%s)" % (self.url, commit[:12]), out)
        with _cwd(self.dir):
            run_cargo_rattle("pack", str(self.repo))
        packed = cargo_rattle.sha256_file(self.dir / "tiny-0.1.0.zip")
        self.assertEqual(self.entries(), {"tiny": {
            "version": "0.1.0", "git": self.url, "commit": commit, "sha256": packed}})

    def test_a_branch_a_tag_and_a_commit_are_found(self):
        first = self.tiny()
        self.git("tag", "light")
        self.git("tag", "-a", "-m", "t", "v0.1.0")
        self.git("checkout", "-q", "-b", "work/next")
        second = self.tiny("0.1.1")
        self.git("checkout", "-q", "main")
        third = self.tiny("0.1.2")
        for argv, commit in (((), third), (("--branch", "work/next"), second), (("--tag", "light"), first),
                             (("--tag", "v0.1.0"), first), (("--rev", first), first),
                             (("--rev", second[:9]), second), (("--rev", "refs/heads/work/next"), second)):
            with self.subTest(argv=argv):
                self.add(*argv)
                self.assertEqual(self.entries()["tiny"]["commit"], commit)

    def test_a_later_push_does_not_move_the_entry(self):
        self.tiny()
        self.add()
        before = self.entries()
        make_package(self.repo, name="tiny")
        (self.repo / "src" / "lib.rt").write_text("pub fn changed() {}\n")
        self.commit()
        self.rattle("vendor")
        self.assertEqual(self.entries(), before)
        self.assertIn("answer", (self.prog / "vendor/tiny/src/lib.rt").read_text())

    def test_what_is_not_there_or_not_a_name_is_refused(self):
        self.tiny()
        self.refused("git-failed", "--branch", "nope")
        self.refused("git-failed", "--tag", "nope")
        self.refused("has the one commit", "--rev", "0123456")
        self.refused("has the one commit", "--rev", "0" * 39 + "1")
        self.refused("--rev takes a commit", "--rev", "main")
        for name in ("a:b", "*", "a..b", "a b", "", "x^", "a@{1}"):
            with self.subTest(name=name):
                self.refused("is not the name of a branch", "--branch", name)

    def test_a_package_name_the_build_cannot_use_is_refused(self):
        make_package(self.repo, name="Bad")
        self.commit()
        self.refused("lowercase letters and digits")

    def test_a_package_version_the_build_cannot_use_is_refused(self):
        make_package(self.repo, name="tiny", version="0.1")
        self.commit()
        self.refused("three numbers")

    def test_a_malformed_requires_is_refused_before_the_entry_is_written(self):
        # A stranger's Rattle.json is read before anything is written here: `requires` has
        # to be an object of version texts, and a refusal leaves the program's file alone.
        self.tiny()
        manifest = json.loads((self.repo / "Rattle.json").read_text())
        for requires in (["http"], {"http": 1}, "http"):
            with self.subTest(requires=requires):
                manifest["requires"] = requires
                (self.repo / "Rattle.json").write_text(json.dumps(manifest) + "\n")
                self.commit()
                err = self.refused("requires")
                self.assertNotIn("Traceback", err)

    def test_a_requires_of_version_texts_is_named_in_the_note(self):
        self.tiny()
        manifest = json.loads((self.repo / "Rattle.json").read_text())
        manifest["requires"] = {"http": "0.1.0", "json": "1.2.3"}
        (self.repo / "Rattle.json").write_text(json.dumps(manifest) + "\n")
        self.commit()
        out, _ = self.add()
        self.assertIn("note: it requires http 0.1.0, json 1.2.3", out)
        self.assertEqual(self.entries()["tiny"]["version"], "0.1.0")

    def test_the_flags_need_git_and_go_one_at_a_time(self):
        self.assertIn("go with --git", self.rattle("add", "tiny", "--tag", "v1", code=1)[1])
        self.assertIn("one of the two", self.add("--path", "x", code=1)[1])
        self.add("--tag", "a", "--branch", "b", code=2)

    # --- which package

    def test_a_package_in_a_folder_is_found_by_its_name(self):
        commit = self.tiny(folder="crates/tiny")
        make_package(self.repo / "crates/other", name="other")
        (self.repo / "Rattle.json").write_text('{"workspace": {"members": ["crates/*"]}}')
        commit = self.commit()
        self.assertIn("has 2 packages", self.refused("name the one to add"))
        self.refused('has no package missing', "missing")
        self.refused("takes the name of a package", "--", "Bad-Name")
        self.add("tiny")
        entry = self.entries()["tiny"]
        self.assertEqual((entry["commit"], entry["folder"]), (commit, "crates/tiny"))
        self.rattle("vendor")
        self.assertEqual(sorted(p.relative_to(self.prog / "vendor").as_posix()
                                for p in (self.prog / "vendor").rglob("*") if p.is_file()),
                         ["tiny/.cargo-checksum.json", "tiny/Rattle.json", "tiny/src/lib.rt"])

    def test_two_packages_of_one_name_and_a_repository_without_any_are_refused(self):
        (self.repo / "README").write_text("x")
        self.commit()
        self.refused("has no package at the commit")
        self.tiny(folder="a")
        self.tiny(folder="b")
        self.refused("more than once", "tiny")

    # --- what the repository may not do

    def test_a_link_and_a_submodule_are_refused(self):
        commit = self.tiny()
        for mode, name, word in (("120000", self.git("hash-object", "-w", "src/lib.rt"), "link"),
                                 ("160000", commit, "submodule")):
            with self.subTest(word=word):
                self.git("reset", "-q", "--hard", commit)
                self.git("update-index", "--add", "--cacheinfo", "%s,%s,src/other" % (mode, name))
                self.git("commit", "-q", "-m", word)
                self.refused('"src/other" is a %s' % word)

    def test_attributes_and_filters_change_no_byte(self):
        make_package(self.repo, name="tiny")
        (self.repo / ".gitattributes").write_text("*.rt text eol=crlf ident filter=x\nnotes export-ignore\n")
        (self.repo / "notes").write_text("$Id$\n")
        (self.repo / "src" / "lib.rt").write_bytes(b"// $Id$\npub fn f() {}\n")
        self.commit()
        self.add()
        self.rattle("vendor")
        self.assertEqual((self.prog / "vendor/tiny/src/lib.rt").read_bytes(), b"// $Id$\npub fn f() {}\n")
        self.assertTrue((self.prog / "vendor/tiny/notes").is_file())

    def test_the_callers_own_repository_variables_are_not_used(self):
        self.tiny()
        with mock.patch.dict(os.environ, {"GIT_DIR": str(self.dir / "nowhere"), "GIT_CONFIG_COUNT": "x"}):
            self.add()
        self.assertFalse((self.dir / "nowhere").exists())

    def test_an_address_that_is_not_https_or_has_a_token_is_refused_before_git_runs(self):
        with mock.patch.object(cargo_rattle.subprocess, "run", side_effect=AssertionError("git ran")):
            for url in ("http://example.org/a", "ssh://git@example.org/a", "git@example.org:a", "ext::sh -c x",
                        "--upload-pack=x", "https://", "https://u:secret@example.org/a", "https://example.org/a?b",
                        "https://example.org/a\nb", "file://host/a", "https://-/" + "a" * 2000):
                with self.subTest(url=url):
                    _, err = self.rattle("add", "--git=" + url, code=1)
                    self.assertNotIn("secret", err)

    def test_a_missing_git_is_said(self):
        with mock.patch.object(cargo_rattle, "program_on_path", return_value=None):
            self.refused("git-missing")

    # --- the entry in the other commands

    def edit(self, **changes):
        entry = {**self.entries()["tiny"], **changes}
        (self.prog / "Rattle.json").write_text(json.dumps({"packages": {
            "tiny": {k: v for k, v in entry.items() if v is not None}}}))

    def test_vendor_checks_the_sha256_and_the_form_of_the_entry(self):
        commit = self.tiny()
        blob = self.git("rev-parse", "HEAD:src/lib.rt")
        self.git("tag", "-a", "-m", "t", "v1")
        self.add()
        good = self.entries()["tiny"]
        for changes, words in (({"sha256": "0" * 64}, "the archive has the sha256"),
                               ({"commit": "main"}, "full name of a commit"),
                               ({"commit": commit[:12]}, "full name of a commit"),
                               ({"commit": self.git("rev-parse", "v1")}, "is not a commit"),
                               ({"commit": blob}, "could not download"),
                               ({"commit": None}, "neither `path`"), ({"url": "https://example.org/a.zip"}, "neither `path`"),
                               ({"git": "ext::sh"}, "has to start with https://"),
                               ({"folder": "../x"}, "folder of the repository"),
                               ({"folder": "src"}, "has no package tiny")):
            with self.subTest(changes=changes):
                self.edit(**changes)
                self.assertIn(words, self.rattle("vendor", code=1)[1])
                self.assertFalse((self.prog / "vendor").exists())
                (self.prog / "Rattle.json").write_text(json.dumps({"packages": {"tiny": good}}))

    def test_lock_metadata_and_update_know_the_source(self):
        self.tiny()
        self.add()
        entry = self.entries()["tiny"]
        source = {"kind": "git", **{k: entry[k] for k in ("git", "commit", "sha256")}}
        self.assertIn("--offline allows no download", self.rattle("lock", "--offline", code=1)[1])
        self.rattle("lock")
        lock = json.loads((self.prog / "Rattle.lock.json").read_text())
        self.assertEqual(lock["packages"], [{"name": "tiny", "version": "0.1.0", "source": source,
                                             "requires": {}}])
        self.rattle("lock", "--locked")
        self.assertEqual(json.loads(self.rattle("metadata")[0])["packages"][0]["source"], source)
        index = self.dir / "index"
        index.mkdir()
        out, _ = self.rattle("update", "--index", str(index))
        self.assertIn("tiny stays at 0.1.0 (a git dependency", out)
        self.assertEqual(self.entries()["tiny"], entry)
        (self.repo / "src" / "lib.rt").write_text("pub fn g() {}\n")
        self.commit()
        self.add()
        self.assertIn("source is", self.rattle("lock", "--locked", code=1)[1])

    def test_an_archive_that_is_here_is_taken_without_git(self):
        self.tiny()
        self.add()
        with _cwd(self.dir):
            run_cargo_rattle("pack", str(self.repo))
        with mock.patch.object(cargo_rattle, "program_on_path", return_value=None):
            self.rattle("vendor", "--offline", "--archives", str(self.dir))
        self.assertTrue((self.prog / "vendor/tiny/src/lib.rt").is_file())

    def test_a_folder_in_its_place_says_how_to_go_back(self):
        commit = self.tiny()
        self.add()
        out, _ = self.rattle("add", "--path", str(self.repo))
        self.assertIn("to go back: cargo rattle add --git %s --rev %s tiny" % (self.url, commit), out)

    def test_a_build_takes_the_package_from_the_commit(self):
        self.tiny()
        make_package(self.prog, name="app")
        self.add()
        with _cwd(self.prog):
            project = cargo_rattle.load_project(cargo_rattle.argparse.Namespace())
        package = next(p for p in project.packages if p.name == "tiny")
        self.assertTrue((package.folder / "src/lib.rt").is_file())
        self.assertTrue(package.source.startswith(self.url + "#"))


if __name__ == "__main__":
    unittest.main()
