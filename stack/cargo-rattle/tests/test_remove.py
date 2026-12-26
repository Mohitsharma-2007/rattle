# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle remove`: what it takes out of Rattle.json, and that a
refusal leaves the file byte for byte as it was. No test opens a connection.

Run: python3 -m unittest discover -s tests -v
"""

import json
import socket
import tempfile
import unittest
import urllib.request
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, run_cargo_rattle
from test_metadata import entry, no_network, write_archive, write_program


class RemoveTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name).resolve()
        self.prog = self.dir / "prog"
        self.prog.mkdir()
        self.cache = self.dir / "cache"
        self.cache.mkdir()

    def run_in(self, folder, *argv):
        with mock.patch.object(urllib.request, "urlopen", no_network), \
                mock.patch.object(urllib.request, "urlretrieve", no_network), \
                mock.patch.object(socket, "create_connection", no_network), _cwd(folder):
            return run_cargo_rattle(*argv)

    def remove(self, *argv, folder=None):
        return self.run_in(folder or self.prog, "remove", *argv)

    def data(self, folder=None):
        return json.loads(((folder or self.prog) / "Rattle.json").read_text(encoding="utf-8"))

    def refused(self, *argv, folder=None, file=None):
        """The words of a refusal, after checking that nothing was written."""
        file = file or self.prog / "Rattle.json"
        before = file.read_bytes()
        code, out, err = self.remove(*argv, folder=folder)
        self.assertEqual(code, 1, out)
        self.assertEqual(file.read_bytes(), before)
        return err

    def packed(self, name, requires=None):
        """The entry of a package whose archive is in the cache."""
        _, digest = write_archive(self.cache, name, "0.1.0", requires=requires)
        return entry("0.1.0", digest, name)

    def chain(self, **extra):
        """A program with http, which requires ascii."""
        write_program(self.prog, {"ascii": self.packed("ascii"),
                                  "http": self.packed("http", {"ascii": "0.1.0"})}, **extra)

    def test_an_entry_goes_and_every_other_key_stays(self):
        write_program(self.prog, {"a": entry("0.1.0", "ab" * 32, "a"),
                                  "b": entry("0.2.0", "cd" * 32, "b")},
                      name="app", version="1.0.0")
        code, out, err = self.remove("a")
        self.assertEqual(code, 0, err)
        self.assertIn("removing a from `packages`", out)
        self.assertEqual(self.data(), {"name": "app", "version": "1.0.0", "packages": {
            "b": entry("0.2.0", "cd" * 32, "b")}})

    def test_the_file_is_written_as_add_writes_it(self):
        write_program(self.prog, {"a": entry("0.1.0", "ab" * 32, "a")})
        self.remove("a")
        self.assertEqual((self.prog / "Rattle.json").read_bytes(), b'{\n  "packages": {}\n}\n')

    def test_the_requires_of_the_program_goes_too(self):
        write_program(self.prog, {"a": self.packed("a")}, requires={"a": "0.1.0"})
        code, out, err = self.remove("a")
        self.assertEqual(code, 0, err)
        self.assertIn("from `packages` and `requires`", out)
        self.assertEqual(self.data(), {"requires": {}, "packages": {}})

    def test_a_name_that_only_requires_has(self):
        write_program(self.prog, {}, requires={"a": "0.1.0"})
        self.assertEqual(self.remove("a")[0], 0)
        self.assertEqual(self.data()["requires"], {})

    def test_an_unknown_name_is_refused_and_a_known_one_beside_it_stays(self):
        write_program(self.prog, {"a": entry("0.1.0", "ab" * 32, "a")})
        err = self.refused("a", "zlib")
        self.assertIn('no dependency "zlib"; it lists a.', err)

    def test_a_package_that_another_one_requires_is_refused(self):
        self.chain()
        err = self.refused("ascii", "--archives", str(self.cache))
        self.assertIn("ascii is required by http", err)

    def test_both_together_are_removed(self):
        self.chain()
        code, _, err = self.remove("ascii", "http", "--archives", str(self.cache))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.data()["packages"], {})

    def test_two_packages_that_require_each_other_are_removed_together(self):
        write_program(self.prog, {"a": self.packed("a", {"b": "0.1.0"}),
                                  "b": self.packed("b", {"a": "0.1.0"})})
        self.assertIn("a is required by b", self.refused("a", "--archives", str(self.cache)))
        self.assertEqual(self.remove("a", "b", "--archives", str(self.cache))[0], 0)
        self.assertEqual(self.data()["packages"], {})

    def test_a_kept_package_keeps_what_it_requires(self):
        # top (stays) requires mid, and mid requires low: neither of the two can go.
        write_program(self.prog, {"low": self.packed("low"),
                                  "mid": self.packed("mid", {"low": "0.1.0"}),
                                  "top": self.packed("top", {"mid": "0.1.0"})})
        err = self.refused("low", "mid", "--archives", str(self.cache))
        self.assertIn("low is required by mid", err)
        self.assertIn("mid is required by top", err)

    def test_a_needed_package_in_requires_loses_only_that_line(self):
        self.chain(requires={"ascii": "0.1.0", "http": "0.1.0"})
        code, out, err = self.remove("ascii", "--archives", str(self.cache))
        self.assertEqual(code, 0, err)
        self.assertIn("it stays in `packages`: http requires it", out)
        self.assertEqual(self.data()["requires"], {"http": "0.1.0"})
        self.assertEqual(sorted(self.data()["packages"]), ["ascii", "http"])

    def test_what_nothing_requires_any_more_is_named_and_kept(self):
        self.chain()
        code, out, err = self.remove("http", "--archives", str(self.cache))
        self.assertEqual(code, 0, err)
        self.assertIn("no listed package requires ascii any more", out)
        self.assertEqual(list(self.data()["packages"]), ["ascii"])

    def test_only_dependencies_that_nothing_else_needs_are_suggested(self):
        write_program(self.prog, {
            "ascii": self.packed("ascii"),
            "bytes": self.packed("bytes"),
            "text": self.packed("text"),
            "http": self.packed("http", {"ascii": "0.1.0", "bytes": "0.1.0", "text": "0.1.0"}),
            "csv": self.packed("csv", {"ascii": "0.1.0"}),
        }, requires={"bytes": "0.1.0", "http": "0.1.0", "csv": "0.1.0"})
        code, out, err = self.remove("http", "--archives", str(self.cache))
        self.assertEqual(code, 0, err)
        self.assertIn("no listed package requires text any more", out)
        self.assertEqual(sorted(self.data()["packages"]), ["ascii", "bytes", "csv", "text"])
        self.assertEqual(self.data()["requires"], {"bytes": "0.1.0", "csv": "0.1.0"})

    def test_an_unknown_package_prevents_a_suggestion_to_remove_more(self):
        write_program(self.prog, {
            "ascii": self.packed("ascii"),
            "http": self.packed("http", {"ascii": "0.1.0"}),
            "csv": entry("0.1.0", "ab" * 32, "csv"),
        })
        code, out, err = self.remove("http", "--archives", str(self.cache))
        self.assertEqual(code, 0, err)
        self.assertIn("what csv requires is not known", out)
        self.assertNotIn("no listed package requires", out)
        self.assertEqual(sorted(self.data()["packages"]), ["ascii", "csv"])

    def test_the_lock_file_says_what_an_absent_archive_requires(self):
        self.chain()
        self.assertEqual(self.run_in(self.prog, "lock", "--offline", "--archives",
                                     str(self.cache))[0], 0)
        lock = (self.prog / "Rattle.lock.json").read_bytes()
        self.assertIn("ascii is required by http", self.refused("ascii"))
        code, out, err = self.remove("http")
        self.assertEqual(code, 0, err)
        self.assertIn("run `cargo rattle lock`", out)
        self.assertEqual((self.prog / "Rattle.lock.json").read_bytes(), lock)

    def test_a_lock_about_another_archive_is_not_believed(self):
        self.chain()
        self.run_in(self.prog, "lock", "--offline", "--archives", str(self.cache))
        data = self.data()
        data["packages"]["http"]["sha256"] = "ef" * 32
        write_program(self.prog, data["packages"])
        code, out, err = self.remove("ascii")
        self.assertEqual(code, 0, err)
        self.assertIn("warning: what http requires is not known here", out)

    def test_a_path_package_is_read_from_its_folder(self):
        lib = self.dir / "lib"
        lib.mkdir()
        (lib / "Rattle.json").write_text(json.dumps(
            {"name": "lib", "version": "0.1.0", "crates": {"lib": {"path": "."}},
             "requires": {"ascii": "0.1.0"}}), encoding="utf-8")
        write_program(self.prog, {"ascii": entry("0.1.0", "ab" * 32, "ascii"),
                                  "lib": {"version": "0.1.0", "path": "../lib"}})
        self.assertIn("ascii is required by lib", self.refused("ascii"))

    def test_dry_run_writes_nothing(self):
        write_program(self.prog, {"a": entry("0.1.0", "ab" * 32, "a")})
        before = (self.prog / "Rattle.json").read_bytes()
        code, out, _ = self.remove("a", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("removing a", out)
        self.assertIn("because of --dry-run", out)
        self.assertEqual((self.prog / "Rattle.json").read_bytes(), before)

    def test_no_manifest_and_no_name(self):
        code, _, err = self.remove("a")
        self.assertEqual(code, 1)
        self.assertIn("no Rattle.json in", err)
        self.assertEqual(self.remove()[0], 2)

    def test_package_outside_a_workspace_has_to_be_this_one(self):
        write_program(self.prog, {"a": entry("0.1.0", "ab" * 32, "a")},
                      name="app", version="1.0.0")
        self.assertIn("is not in a workspace", self.refused("a", "-p", "other"))
        self.assertEqual(self.remove("a", "-p", "app")[0], 0)

    def workspace(self):
        root = self.dir / "ws"
        for member in ("one", "two"):
            (root / member).mkdir(parents=True)
            write_program(root / member, {"a": entry("0.1.0", "ab" * 32, "a")})
        (root / "Rattle.json").write_text('{"workspace": {"members": ["*"]}}', encoding="utf-8")
        return root

    def test_the_member_that_you_are_in_changes_and_no_other(self):
        root = self.workspace()
        code, _, err = self.remove("a", folder=root / "one")
        self.assertEqual(code, 0, err)
        self.assertEqual(self.data(root / "one")["packages"], {})
        self.assertEqual(list(self.data(root / "two")["packages"]), ["a"])

    def two_members(self, one, two):
        """A workspace of two members with these `packages`; `two` requires tiny too."""
        root = self.dir / "ws"
        for member, packages, more in (("one", one, {}), ("two", two, {"requires": {"tiny": "0.1.0"}})):
            (root / member).mkdir(parents=True)
            write_program(root / member, packages, name=member, version="0.1.0", crates={}, **more)
        (root / "Rattle.json").write_text('{"workspace": {"members": ["one", "two"]}}', encoding="utf-8")
        return root

    def lock_works(self, root):
        code, _, err = self.run_in(root, "lock", "--offline", "--archives", str(self.cache))
        self.assertEqual(code, 0, err)

    def test_an_entry_that_another_member_requires_stays(self):
        root = self.two_members({"tiny": self.packed("tiny")}, {})
        self.lock_works(root)
        for folder, argv in ((root, ("-p", "one")), (root / "one", ())):
            err = self.refused("tiny", *argv, folder=folder, file=root / "one" / "Rattle.json")
            self.assertIn('tiny is required by the member "two"', err)
        self.lock_works(root)
        write_program(root / "two", {}, name="two", version="0.1.0", crates={}, requires={})
        self.assertEqual(self.remove("tiny", "-p", "one", folder=root)[0], 0)
        self.assertEqual(self.data(root / "one")["packages"], {})
        self.lock_works(root)

    def test_an_entry_that_a_package_of_another_member_requires_stays(self):
        root = self.two_members({"ascii": self.packed("ascii"), "tiny": self.packed("tiny")},
                                {"http": self.packed("http", {"ascii": "0.1.0"})})
        self.lock_works(root)
        file = root / "one" / "Rattle.json"
        words = 'ascii is required by http (which the member "two" lists)'
        self.assertIn(words, self.refused("ascii", "--archives", str(self.cache), folder=root / "one", file=file))
        self.assertIn(words, self.refused("ascii", folder=root / "one", file=file))  # from the lock
        self.lock_works(root)

    def test_a_package_that_goes_here_and_stays_in_another_member_still_needs_its_own(self):
        http = self.packed("http", {"ascii": "0.1.0"})
        root = self.two_members({"http": http, "ascii": self.packed("ascii"), "tiny": self.packed("tiny")},
                                {"http": http})
        self.lock_works(root)
        err = self.refused("http", "ascii", folder=root / "one", file=root / "one" / "Rattle.json")
        self.assertIn('ascii is required by http (which the member "two" lists)', err)
        self.assertEqual(self.remove("http", folder=root / "one")[0], 0)
        self.lock_works(root)

    def test_an_entry_that_the_other_member_lists_itself_goes(self):
        tiny = self.packed("tiny")
        root = self.two_members({"tiny": tiny}, {"tiny": tiny})
        code, out, err = self.remove("tiny", "-p", "one", folder=root)
        self.assertEqual(code, 0, err)
        self.assertNotIn("warning", out)
        self.assertEqual(self.data(root / "one")["packages"], {})
        self.lock_works(root)

    def test_what_another_member_needs_loses_only_the_requires_line(self):
        root = self.two_members({"tiny": self.packed("tiny")}, {})
        write_program(root / "one", self.data(root / "one")["packages"], name="one", version="0.1.0",
                      crates={}, requires={"tiny": "0.1.0"})
        code, out, err = self.remove("tiny", folder=root / "one")
        self.assertEqual(code, 0, err)
        self.assertIn('it stays in `packages`: the member "two" requires it', out)
        self.assertEqual((self.data(root / "one")["requires"], list(self.data(root / "one")["packages"])),
                         ({}, ["tiny"]))
        self.lock_works(root)

    def test_what_another_member_needs_is_not_suggested_for_removal(self):
        root = self.two_members({"tiny": self.packed("tiny"), "ascii": self.packed("ascii"),
                                 "http": self.packed("http", {"tiny": "0.1.0", "ascii": "0.1.0"})}, {})
        code, out, err = self.remove("http", "--archives", str(self.cache), folder=root / "one")
        self.assertEqual(code, 0, err)
        self.assertIn("no listed package requires ascii any more", out)
        self.lock_works(root)

    def test_a_package_of_another_member_that_is_not_here_is_named(self):
        root = self.two_members({"ascii": self.packed("ascii"), "tiny": self.packed("tiny")},
                                {"csv": entry("0.1.0", "ab" * 32, "csv")})
        code, out, err = self.remove("ascii", "--archives", str(self.cache), folder=root / "one")
        self.assertEqual(code, 0, err)
        self.assertIn("warning: what csv requires is not known here", out)

    def test_the_root_needs_a_member(self):
        root = self.workspace()
        file = root / "one" / "Rattle.json"
        self.assertIn("name the member", self.refused("a", folder=root, file=file))
        self.assertIn('no member "three"', self.refused("a", "-p", "three", folder=root, file=file))
        code, out, err = self.remove("a", "-p", "two", folder=root)
        self.assertEqual(code, 0, err)
        self.assertIn("wrote two/Rattle.json", out)
        self.assertEqual(self.data(root / "two")["packages"], {})
        self.assertEqual(list(self.data(root / "one")["packages"]), ["a"])


if __name__ == "__main__":
    unittest.main()
