# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for what `cargo rattle add URL` does when the archive cannot be had or is not one that
`vendor` and `publish` accept: a refusal with its reason, no traceback, and no entry written.
No test opens a connection.

Run: python3 -m unittest discover -s tests -v
"""

import hashlib
import json
import tempfile
import unittest
import urllib.error
import urllib.request
import zipfile
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, cargo_rattle, make_package, run_cargo_rattle


def manifest(name="evil", version="0.1.0"):
    return json.dumps({"name": name, "version": version,
                       "crates": {name: {"path": ".", "deps": ["std"]}}})


class AddErrorTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name)
        self.prog = self.dir / "prog"
        self.prog.mkdir()

    def add(self, url, code):
        with _cwd(self.prog):
            got, out, err = run_cargo_rattle("add", url)
        self.assertEqual(got, code, out + err)
        return out, err

    def archive(self, entries, name="evil.zip", symlinks=()):
        path = self.dir / name
        with zipfile.ZipFile(path, "w") as z:
            for entry, data in entries:
                info = zipfile.ZipInfo(entry)
                info.external_attr = (0o120777 if entry in symlinks else 0o644) << 16
                z.writestr(info, data)
        return path

    def assert_nothing_written(self):
        self.assertFalse((self.prog / "Rattle.json").exists())

    # --- a download that fails

    def test_an_answer_that_is_not_200_is_a_refusal_not_a_traceback(self):
        def opener(self_, request, timeout=None):
            raise urllib.error.HTTPError(request.full_url, 404, "File not found", {}, None)
        with mock.patch.object(urllib.request.OpenerDirector, "open", opener):
            _, err = self.add("https://example.org/missing.zip", 1)
        self.assertIn("answered 404", err)
        self.assertNotIn("Traceback", err)
        self.assert_nothing_written()

    def test_a_server_that_cannot_be_reached_is_a_refusal_not_a_traceback(self):
        def opener(self_, request, timeout=None):
            raise urllib.error.URLError(ConnectionRefusedError(111, "Connection refused"))
        with mock.patch.object(urllib.request.OpenerDirector, "open", opener):
            _, err = self.add("https://example.org/t.zip", 1)
        self.assertIn("could not be read", err)
        self.assertIn("Connection refused", err)
        self.assert_nothing_written()

    def test_a_download_has_the_size_limit_and_the_entry_has_the_hash_of_what_came(self):
        folder = make_package(self.dir / "pkg")
        with _cwd(folder):
            run_cargo_rattle("pack")
        data = (folder / "demo-0.1.0.zip").read_bytes()
        asked = []

        def fake(url, most, missing_ok=False):
            asked.append((url, most))
            return data

        with mock.patch.object(cargo_rattle, "fetch", fake):
            self.add("https://example.org/demo-0.1.0.zip", 0)
        self.assertEqual(asked, [("https://example.org/demo-0.1.0.zip", cargo_rattle.MOST_BYTES)])
        entry = json.loads((self.prog / "Rattle.json").read_text())["packages"]["demo"]
        self.assertEqual(entry["sha256"], hashlib.sha256(data).hexdigest())

    def test_a_file_url_that_is_not_there_is_a_refusal_not_a_traceback(self):
        missing = (self.dir / "nothing.zip").as_uri()
        _, err = self.add(missing, 1)
        self.assertIn("could not read", err)
        self.assertNotIn("Traceback", err)
        self.assert_nothing_written()

    # --- an archive that vendor and publish refuse

    def test_an_archive_with_a_name_that_leaves_its_folder_is_refused(self):
        cases = {
            "dots": [("evil-0.1.0/../../escaped.txt", "x")],
            "absolute": [("/tmp/escaped.txt", "x")],
            "backslash": [("evil-0.1.0\\..\\escaped.txt", "x")],
            "other top folder": [("other-0.1.0/src/lib.rt", "x")],
            "windows device": [("evil-0.1.0/src/con.rt", "x")],
        }
        for label, extra in cases.items():
            with self.subTest(label):
                path = self.archive([("evil-0.1.0/Rattle.json", manifest()),
                                     ("evil-0.1.0/src/lib.rt", "x")] + extra)
                _, err = self.add(path.as_uri(), 1)
                self.assertIn("refused (zip-name", err)
                self.assert_nothing_written()

    def test_an_archive_with_a_link_is_refused(self):
        path = self.archive([("evil-0.1.0/Rattle.json", manifest()),
                             ("evil-0.1.0/src/link", "/etc/passwd")],
                            symlinks=("evil-0.1.0/src/link",))
        _, err = self.add(path.as_uri(), 1)
        self.assertIn("zip-symlink", err)
        self.assert_nothing_written()

    def test_an_archive_whose_manifest_has_another_name_than_its_folder_is_refused(self):
        path = self.archive([("evil-0.1.0/Rattle.json", manifest("../x"))])
        _, err = self.add(path.as_uri(), 1)
        self.assertIn("manifest-identity", err)
        self.assert_nothing_written()

    def test_an_archive_whose_name_the_build_cannot_use_is_refused(self):
        path = self.archive([("Evil-0.1.0/Rattle.json", manifest(name="Evil"))])
        _, err = self.add(path.as_uri(), 1)
        self.assertIn("lowercase letters and digits", err)
        self.assertNotIn("Traceback", err)
        self.assert_nothing_written()

    def test_an_archive_whose_version_is_not_three_numbers_is_refused(self):
        path = self.archive([("evil-0.1/Rattle.json", manifest(version="0.1"))])
        _, err = self.add(path.as_uri(), 1)
        self.assertIn("three numbers", err)
        self.assertNotIn("Traceback", err)
        self.assert_nothing_written()

    def test_an_entry_that_was_there_stays_when_the_new_archive_is_refused(self):
        (self.prog / "Rattle.json").write_text('{"packages": {"keep": {"version": "1.0.0", '
                                               '"path": "../keep"}}}\n', encoding="utf-8")
        before = (self.prog / "Rattle.json").read_bytes()
        path = self.archive([("other-0.1.0/Rattle.json", manifest())])
        self.add(path.as_uri(), 1)
        self.assertEqual((self.prog / "Rattle.json").read_bytes(), before)

    def test_a_broken_manifest_of_the_program_is_named_before_anything_is_fetched(self):
        path = self.archive([("evil-0.1.0/Rattle.json", manifest()), ("evil-0.1.0/src/lib.rt", "")])
        file = self.prog / "Rattle.json"
        for text, words in (('{"packages": ', "is not valid JSON: Expecting value: line 1"),
                            ("[1]", "is not a JSON object"), ("\udcff", "is not valid JSON"),
                            ('{"packages": [1]}', "has to be an object")):
            before = text.encode("utf-8", "surrogateescape")
            file.write_bytes(before)
            for argv in ((path.as_uri(),), ("https://example.org/evil-0.1.0.zip",), ("evil",),
                         ("--git", "https://example.org/evil"), ("--path", str(self.dir))):
                with self.subTest(text=text, argv=argv), _cwd(self.prog), \
                        mock.patch.object(cargo_rattle, "fetch", side_effect=AssertionError("fetched")), \
                        mock.patch.object(cargo_rattle, "_GitRepo", side_effect=AssertionError("fetched")):
                    code, out, err = run_cargo_rattle("add", *argv)
                    self.assertEqual(code, 1, out + err)
                    self.assertIn("%s %s" % (file.name, words), err)
                    self.assertEqual(file.read_bytes(), before)


if __name__ == "__main__":
    unittest.main()
