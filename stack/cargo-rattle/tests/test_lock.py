# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle lock` and `--locked`: what the lock file holds, when it is
written, and each way that it and Rattle.json can disagree. No test opens a
connection: a download is a replaced function that serves a local file.

Run: python3 -m unittest discover -s tests -v
"""

import hashlib
import json
import socket
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, run_cargo_rattle
from test_metadata import no_network, write_program
from test_vendor import make_archive, served


class LockTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name)
        self.prog = self.dir / "prog"
        self.prog.mkdir()
        self.cache = self.dir / "cache"
        self.cache.mkdir()
        self.lock_path = self.prog / "Rattle.lock.json"

    def file_entry(self, name, version="0.1.0", **kw):
        path, digest = make_archive(self.cache, name, version, **kw)
        return {"version": version, "url": path.as_uri(), "sha256": digest}

    def https_entry(self, name, version="0.1.0", **kw):
        _, digest = make_archive(self.cache, name, version, **kw)
        return {"version": version, "sha256": digest,
                "url": "https://example.org/%s-%s.zip" % (name, version)}

    def run_lock(self, *argv, code=0, command="lock"):
        with mock.patch.object(urllib.request, "urlopen", no_network), \
                mock.patch.object(urllib.request, "urlretrieve", no_network), \
                mock.patch.object(socket, "create_connection", no_network), \
                _cwd(self.prog):
            got, out, err = run_cargo_rattle(command, *argv)
        self.assertEqual(got, code, err)
        return out, err

    def lock(self):
        return json.loads(self.lock_path.read_text())

    def program(self):
        """http requires core; core requires nothing. Both are file:/// archives."""
        core = self.file_entry("core")
        http = self.file_entry("http", requires={"core": "0.1.0"})
        write_program(self.prog, {"http": http, "core": core})
        return {"http": http, "core": core}

    def test_the_lock_names_every_package_with_its_source_and_requirements(self):
        entries = self.program()
        out, _ = self.run_lock()
        self.assertIn("wrote Rattle.lock.json (2 package(s))", out)
        self.assertEqual(self.lock(), {
            "format_version": 1, "requires": {},
            "packages": [
                {"name": "core", "version": "0.1.0", "requires": {},
                 "source": {"kind": "url", "url": entries["core"]["url"],
                           "sha256": entries["core"]["sha256"]}},
                {"name": "http", "version": "0.1.0", "requires": {"core": "0.1.0"},
                 "source": {"kind": "url", "url": entries["http"]["url"],
                           "sha256": entries["http"]["sha256"]}}]})
        self.assertTrue(self.lock_path.read_text().endswith("}\n"))
        self.assertNotIn("\r", self.lock_path.read_text())

    def test_a_path_package_is_locked_by_its_path(self):
        folder = self.dir / "mine"
        folder.mkdir()
        (folder / "Rattle.json").write_text(json.dumps(
            {"name": "mine", "version": "0.3.0", "requires": {}, "crates": {}}))
        write_program(self.prog, {"mine": {"version": "0.3.0", "path": "../mine"}})
        self.run_lock()
        self.assertEqual(self.lock()["packages"], [
            {"name": "mine", "version": "0.3.0", "requires": {},
             "source": {"kind": "path", "path": "../mine"}}])

    def test_the_programs_own_requires_are_recorded(self):
        entries = self.program()
        write_program(self.prog, {"http": entries["http"], "core": entries["core"]},
                      requires={"http": "0.1.0"}, name="app", version="1.0.0")
        self.run_lock()
        self.assertEqual(self.lock()["requires"], {"http": "0.1.0"})

    def test_a_second_run_writes_nothing(self):
        self.program()
        self.run_lock()
        before = self.lock_path.stat().st_mtime_ns
        out, _ = self.run_lock()
        self.assertIn("is unchanged", out)
        self.assertEqual(self.lock_path.stat().st_mtime_ns, before)

    def test_a_missing_requirement_is_refused_and_nothing_is_written(self):
        http = self.file_entry("http", requires={"core": "0.1.0"})
        write_program(self.prog, {"http": http})
        _, err = self.run_lock(code=1)
        self.assertIn("http requires core 0.1.0, and `packages` has no core", err)
        self.assertFalse(self.lock_path.exists())

    def test_a_version_that_is_too_old_is_refused(self):
        http = self.file_entry("http", requires={"core": "0.2.0"})
        write_program(self.prog, {"http": http, "core": self.file_entry("core")})
        _, err = self.run_lock(code=1)
        self.assertIn("http requires core 0.2.0, and `packages` lists 0.1.0", err)
        self.assertFalse(self.lock_path.exists())

    def test_a_requirement_that_is_not_three_numbers_is_refused(self):
        http = self.file_entry("http", requires={"core": "0.1"})
        write_program(self.prog, {"http": http, "core": self.file_entry("core")})
        _, err = self.run_lock(code=1)
        self.assertIn("http requires core 0.1, and `packages` lists 0.1.0", err)

    def test_the_programs_requires_are_checked_too(self):
        write_program(self.prog, {"core": self.file_entry("core")},
                      requires={"core": "0.1.0", "http": "0.1.0"})
        _, err = self.run_lock(code=1)
        self.assertIn("the program requires http 0.1.0, and `packages` has no http", err)

    def test_an_archive_with_the_wrong_hash_is_refused(self):
        entry = self.file_entry("core")
        entry["sha256"] = "0" * 64
        write_program(self.prog, {"core": entry})
        _, err = self.run_lock(code=1)
        self.assertIn("core: core-0.1.0.zip has another sha256", err)
        self.assertFalse(self.lock_path.exists())

    def test_an_https_archive_is_downloaded_and_its_requirements_are_read(self):
        core = self.https_entry("core")
        http = self.https_entry("http", requires={"core": "0.1.0"})
        write_program(self.prog, {"http": http, "core": core})
        asked = []

        def serve(url):
            asked.append(url)
            return (self.cache / url.rsplit("/", 1)[1]).read_bytes()

        with served(serve), _cwd(self.prog):
            code, _, err = run_cargo_rattle("lock")
        self.assertEqual(code, 0, err)
        self.assertEqual(sorted(asked), [core["url"], http["url"]])
        self.assertEqual(self.lock()["packages"][1]["requires"], {"core": "0.1.0"})

    def test_a_failed_download_is_named_and_writes_nothing(self):
        write_program(self.prog, {"http": self.https_entry("http")})

        def fail(url):
            raise urllib.error.URLError("no route")

        with served(fail), _cwd(self.prog):
            code, _, err = run_cargo_rattle("lock")
        self.assertEqual(code, 1)
        self.assertIn("http: could not download https://example.org/http-0.1.0.zip", err)
        self.assertFalse(self.lock_path.exists())

    def test_a_package_name_that_is_a_path_writes_no_file_there(self):
        mine = self.dir / "mine-1.0.0.zip"
        for body in (b"another", b"another with the right sha256"):
            mine.write_bytes(b"my file")
            sha256 = hashlib.sha256(b"another with the right sha256").hexdigest()
            write_program(self.prog, {str(self.dir / "mine"): {
                "version": "1.0.0", "url": "https://example.org/a.zip", "sha256": sha256}})
            asked = []
            with self.subTest(body=body), served(lambda url: asked.append(url) or body), \
                    _cwd(self.prog):
                code, _, err = run_cargo_rattle("lock")
                self.assertEqual(mine.read_bytes(), b"my file")
                self.assertEqual((code, asked), (1, []))
                self.assertIn("a name has only lowercase letters and digits", err)
                self.assertFalse(self.lock_path.exists())

    def test_a_version_that_is_not_three_numbers_is_not_downloaded(self):
        for version in ("/../../mine-1.0.0", "0.1", "0.1.0\n"):
            write_program(self.prog, {"http": dict(self.https_entry("http"), version=version)})
            asked = []
            with self.subTest(version=version), served(lambda url: asked.append(url) or b""), \
                    _cwd(self.prog):
                code, _, _ = run_cargo_rattle("lock")
                self.assertEqual((code, asked), (1, []))

    def test_the_archives_folder_is_used_before_a_download(self):
        write_program(self.prog, {"http": self.https_entry("http")})
        self.run_lock("--archives", str(self.cache))
        self.assertEqual(self.lock()["packages"][0]["requires"], {})

    def test_an_archive_that_is_here_counts_beside_one_that_is_downloaded(self):
        entries = {"core": self.https_entry("core"), "near": self.file_entry("near"),
                   "http": self.https_entry("http", requires={"core": "0.1.0"})}
        write_program(self.prog, entries)
        locks = []
        for away in ("core", "http"):
            file = self.cache / (away + "-0.1.0.zip")
            data, asked = file.read_bytes(), []
            file.unlink()
            self.lock_path.unlink(missing_ok=True)
            with served(lambda url: asked.append(url) or data), _cwd(self.prog):
                code, _, err = run_cargo_rattle("lock", "--archives", str(self.cache))
            file.write_bytes(data)
            self.assertEqual(code, 0, err)
            self.assertEqual(asked, [entries[away]["url"]])
            locks.append(self.lock())
        self.assertEqual({p["name"]: p["requires"] for p in locks[0]["packages"]},
                         {"core": {}, "http": {"core": "0.1.0"}, "near": {}})
        self.assertEqual(locks[0], locks[1])

    def test_a_wrong_archive_that_is_here_is_named_beside_a_download(self):
        core, http = self.https_entry("core"), self.https_entry("http")
        write_program(self.prog, {"core": dict(core, sha256="0" * 64), "http": http})
        data = (self.cache / "http-0.1.0.zip").read_bytes()
        (self.cache / "http-0.1.0.zip").unlink()
        with served(lambda url: data), _cwd(self.prog):
            code, _, err = run_cargo_rattle("lock", "--archives", str(self.cache))
        self.assertEqual(code, 1)
        self.assertIn("core: core-0.1.0.zip has another sha256", err)
        self.assertFalse(self.lock_path.exists())

    def test_offline_without_the_archive_or_a_lock_is_refused(self):
        write_program(self.prog, {"http": self.https_entry("http")})
        _, err = self.run_lock("--offline", code=1)
        self.assertIn("http: its archive is not here and --offline", err)

    def test_offline_takes_what_it_cannot_read_from_the_old_lock(self):
        entry = self.https_entry("http", requires={"core": "0.1.0"})
        core = self.file_entry("core")
        write_program(self.prog, {"http": entry, "core": core})
        self.run_lock("--archives", str(self.cache))
        before = self.lock_path.read_text()
        self.run_lock("--offline")  # no archive of http here: the lock says what it requires
        self.assertEqual(self.lock_path.read_text(), before)

    def test_offline_does_not_trust_the_old_lock_for_another_archive(self):
        entry = self.https_entry("http")
        write_program(self.prog, {"http": entry})
        self.run_lock("--archives", str(self.cache))
        newer = self.https_entry("http", "0.2.0")
        write_program(self.prog, {"http": newer})
        _, err = self.run_lock("--offline", code=1)
        self.assertIn("http: its archive is not here", err)

    def test_offline_reuses_the_old_lock_when_the_url_moved_and_the_sha256_is_the_same(self):
        entry = self.https_entry("http", requires={"core": "0.1.0"})
        core = self.file_entry("core")
        write_program(self.prog, {"http": entry, "core": core})
        self.run_lock("--archives", str(self.cache))
        before = self.lock()
        moved = dict(entry, url="https://mirror.example.org/http-0.1.0.zip")
        write_program(self.prog, {"http": moved, "core": core})
        self.run_lock("--offline")  # the sha256 is the same: the old lock says what it requires
        old = {p["name"]: p for p in before["packages"]}
        new = {p["name"]: p for p in self.lock()["packages"]}
        self.assertEqual(new["http"]["requires"], old["http"]["requires"])
        self.assertEqual(new["http"]["source"]["url"], moved["url"])

    # --locked

    def test_locked_passes_when_the_lock_is_current_and_changes_nothing(self):
        self.program()
        self.run_lock()
        before = self.lock_path.stat().st_mtime_ns
        out, _ = self.run_lock("--locked")
        self.assertIn("Rattle.lock.json is up to date", out)
        self.assertEqual(self.lock_path.stat().st_mtime_ns, before)

    def test_locked_without_a_lock_file_is_refused(self):
        self.program()
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("--locked needs Rattle.lock.json", err)
        self.assertFalse(self.lock_path.exists())

    def test_locked_refuses_a_package_that_was_added(self):
        entries = self.program()
        self.run_lock()
        write_program(self.prog, {**entries, "extra": self.file_entry("extra")})
        before = self.lock_path.read_text()
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("extra is in Rattle.json and not in the lock", err)
        self.assertEqual(self.lock_path.read_text(), before)

    def test_locked_refuses_a_package_that_was_removed(self):
        entries = self.program()
        self.run_lock()
        write_program(self.prog, {"core": entries["core"]})
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("http is in the lock and not in Rattle.json", err)

    def test_locked_refuses_a_changed_version_and_a_changed_hash(self):
        entries = self.program()
        self.run_lock()
        newer = self.file_entry("core", "0.1.1")
        write_program(self.prog, {"http": entries["http"], "core": newer})
        _, err = self.run_lock("--locked", code=1)
        self.assertIn('core: version is "0.1.0" in the lock, and "0.1.1" in Rattle.json', err)
        self.assertIn("core: source is", err)
        other = dict(entries["core"], sha256="2" * 64)
        write_program(self.prog, {"http": entries["http"], "core": other})
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("core: core-0.1.0.zip has another sha256", err)

    def test_locked_refuses_a_changed_hash_of_an_archive_that_is_not_here(self):
        entry = self.https_entry("http")
        write_program(self.prog, {"http": entry})
        self.run_lock("--archives", str(self.cache))
        write_program(self.prog, {"http": dict(entry, sha256="2" * 64)})
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("http: source is", err)
        self.assertIn("2" * 64, err)

    def test_locked_refuses_a_changed_requires_of_the_program(self):
        entries = self.program()
        self.run_lock()
        write_program(self.prog, entries, requires={"core": "0.1.0"},
                      name="app", version="1.0.0")
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("the program's `requires` is {} in the lock", err)

    def test_locked_refuses_a_path_package_whose_requires_changed(self):
        folder = self.dir / "mine"
        folder.mkdir()
        manifest = {"name": "mine", "version": "0.3.0", "crates": {}}
        (folder / "Rattle.json").write_text(json.dumps(manifest))
        write_program(self.prog, {"mine": {"version": "0.3.0", "path": "../mine"},
                                  "core": self.file_entry("core")})
        self.run_lock()
        (folder / "Rattle.json").write_text(json.dumps({**manifest, "requires": {"core": "0.1.0"}}))
        _, err = self.run_lock("--locked", code=1)
        self.assertIn('mine: requires is {} in the lock, and {"core": "0.1.0"} in its archive', err)

    def test_locked_reads_an_archive_that_is_here_and_it_has_to_agree(self):
        # The lock claims that http requires nothing, but its archive says core.
        entries = self.program()
        self.run_lock()
        lock = self.lock()
        for package in lock["packages"]:
            package["requires"] = {}
        self.lock_path.write_text(json.dumps(lock))
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("http: requires is {} in the lock", err)

    def test_locked_trusts_the_lock_for_an_archive_that_is_not_here(self):
        entry = self.https_entry("http", requires={"core": "0.1.0"})
        core = self.https_entry("core")
        write_program(self.prog, {"http": entry, "core": core})
        self.run_lock("--archives", str(self.cache))
        self.run_lock("--locked")  # no archive here, and no connection: no_network fails

    def test_locked_refuses_a_lock_that_does_not_resolve(self):
        entry = self.https_entry("http", requires={"core": "0.1.0"})
        write_program(self.prog, {"http": entry})
        lock = {"format_version": 1, "requires": {}, "packages": [
            {"name": "http", "version": "0.1.0", "requires": {"core": "0.1.0"},
             "source": {"kind": "url", "url": entry["url"], "sha256": entry["sha256"]}}]}
        self.lock_path.write_text(json.dumps(lock))
        _, err = self.run_lock("--locked", code=1)
        self.assertIn("http requires core 0.1.0, and `packages` has no core", err)

    def test_a_lock_file_that_is_not_one_is_refused_with_a_hint(self):
        self.program()
        for text, words in (("{", "not valid JSON"), ("[]", "not a lock file"),
                            ('{"format_version": 2}', "not a lock file"),
                            ('{"format_version": 1, "packages": 3, "requires": {}}',
                             "not a lock file that this command wrote")):
            self.lock_path.write_text(text)
            _, err = self.run_lock("--locked", code=1)
            self.assertIn(words, err)
            self.assertIn("Rattle.lock.json", err)

    # vendor

    def test_vendor_locked_needs_a_current_lock_and_writes_nothing_without(self):
        self.program()
        _, err = self.run_lock("--locked", code=1, command="vendor")
        self.assertIn("--locked needs Rattle.lock.json", err)
        self.assertFalse((self.prog / "vendor").exists())
        self.run_lock()
        self.run_lock("--locked", command="vendor")
        self.assertTrue((self.prog / "vendor" / "http" / "Rattle.json").is_file())

    def test_vendor_locked_refuses_an_out_of_date_lock(self):
        entries = self.program()
        self.run_lock()
        write_program(self.prog, {"core": entries["core"]})
        _, err = self.run_lock("--locked", code=1, command="vendor")
        self.assertIn("http is in the lock and not in Rattle.json", err)
        self.assertFalse((self.prog / "vendor").exists())

    def test_vendor_frozen_is_locked_and_offline(self):
        write_program(self.prog, {"http": self.https_entry("http")})
        self.run_lock("--archives", str(self.cache))
        # Not locked and offline: the archive is not here, and nothing is downloaded.
        _, err = self.run_lock("--frozen", code=1, command="vendor")
        self.assertIn("http: its archive is not here and --offline", err)
        self.run_lock("--frozen", "--archives", str(self.cache), command="vendor")
        self.assertTrue((self.prog / "vendor" / "http" / "Rattle.json").is_file())


if __name__ == "__main__":
    unittest.main()
