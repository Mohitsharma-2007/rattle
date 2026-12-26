# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle metadata`: the JSON it prints, and that it reads only
local files. No test opens a connection: the network functions are replaced by
ones that fail the test if they are called.

Run: python3 -m unittest discover -s tests -v
"""

import hashlib
import json
import socket
import tempfile
import unittest
import urllib.request
import zipfile
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, cargo_rattle, run_cargo_rattle


def no_network(*_args, **_kwargs):
    raise AssertionError("the command opened a connection")


def write_archive(folder, name, version, requires=None, crates=None):
    """NAME-VERSION.zip in FOLDER with a manifest inside; returns (path, sha256)."""
    manifest = {"name": name, "version": version,
                "crates": crates or {name: {"path": "."}}}
    if requires is not None:
        manifest["requires"] = requires
    path = Path(folder) / ("%s-%s.zip" % (name, version))
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("%s-%s/Rattle.json" % (name, version), json.dumps(manifest))
    return path, hashlib.sha256(path.read_bytes()).hexdigest()


def write_program(folder, packages, requires=None, **extra):
    manifest = dict(extra)
    if requires is not None:
        manifest["requires"] = requires
    manifest["packages"] = packages
    (Path(folder) / "Rattle.json").write_text(json.dumps(manifest), encoding="utf-8")


def entry(version, sha256, name):
    return {"version": version, "sha256": sha256,
            "url": "https://example.org/%s-%s.zip" % (name, version)}


def metadata(*argv):
    with mock.patch.object(urllib.request, "urlopen", no_network), \
            mock.patch.object(urllib.request, "urlretrieve", no_network), \
            mock.patch.object(socket, "create_connection", no_network):
        code, out, err = run_cargo_rattle("metadata", *argv)
    assert code == 0, err
    return json.loads(out)


def node(graph, name):
    return next(n for n in graph["packages"] if n["name"] == name)


class MetadataTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = Path(self._tmp.name)
        self.prog = self.dir / "prog"
        self.prog.mkdir()
        self.cache = self.dir / "cache"
        self.cache.mkdir()

    def test_format_version_and_one_line(self):
        write_program(self.prog, {})
        with _cwd(self.prog):
            code, out, _ = run_cargo_rattle("metadata")
        self.assertEqual(code, 0)
        self.assertEqual(out.count("\n"), 1, "one line, like cargo metadata")
        graph = json.loads(out)
        self.assertEqual(graph["format_version"], 1)
        self.assertEqual(graph["packages"], [])
        self.assertEqual(graph["problems"], [])
        self.assertIsNone(graph["root"]["package"])

    def test_an_unfetched_dependency_is_listed_from_its_entry_without_network(self):
        write_program(self.prog, {"http": entry("0.1.0", "ab" * 32, "http")})
        graph = metadata(str(self.prog))
        http = node(graph, "http")
        self.assertEqual(http["status"], "not-fetched")
        self.assertIsNone(http["local_path"])
        self.assertIsNone(http["dependencies"], "unknown, not empty")
        self.assertIsNone(http["crates"])
        self.assertEqual(http["version"], "0.1.0")
        self.assertEqual(http["source"], {"kind": "url", "sha256": "ab" * 32,
                                          "url": "https://example.org/http-0.1.0.zip"})

    def test_an_archive_in_the_archives_folder_is_read_when_its_hash_matches(self):
        _, digest = write_archive(self.cache, "http", "0.1.0", {"ascii": "0.2.0"},
                                  {"http": {"path": "."}, "http_testing": {"path": "t"}})
        write_program(self.prog, {"http": entry("0.1.0", digest, "http"),
                                  "ascii": entry("0.2.1", "cd" * 32, "ascii")},
                      requires={"http": "0.1.0"})
        graph = metadata(str(self.prog), "--archives", str(self.cache))
        http = node(graph, "http")
        self.assertEqual(http["status"], "archive")
        self.assertEqual(http["local_path"], (self.cache / "http-0.1.0.zip").resolve().as_posix())
        self.assertEqual(http["crates"], ["http", "http_testing"])
        self.assertEqual(http["dependencies"], [
            {"name": "ascii", "req": "0.2.0", "found": True, "compatible": True}])
        self.assertEqual(node(graph, "ascii")["status"], "not-fetched")
        self.assertEqual(graph["root"]["dependencies"], [
            {"name": "http", "req": "0.1.0", "found": True, "compatible": True}])

    def test_an_archive_with_another_hash_is_not_trusted(self):
        write_archive(self.cache, "http", "0.1.0", {"ascii": "0.2.0"})
        write_program(self.prog, {"http": entry("0.1.0", "00" * 32, "http")})
        graph = metadata(str(self.prog), "--archives", str(self.cache))
        http = node(graph, "http")
        self.assertEqual(http["status"], "sha256-mismatch")
        self.assertIsNone(http["local_path"])
        self.assertIsNone(http["dependencies"], "its manifest must not be believed")
        self.assertEqual([p["package"] for p in graph["problems"]], ["http"])

    def test_a_file_url_is_read_without_the_archives_flag(self):
        path, digest = write_archive(self.cache, "http", "0.1.0", {})
        write_program(self.prog, {"http": {"version": "0.1.0", "sha256": digest,
                                           "url": path.resolve().as_uri()}})
        http = node(metadata(str(self.prog)), "http")
        self.assertEqual(http["status"], "archive")
        self.assertEqual(http["dependencies"], [])

    def test_a_path_dependency_is_read_from_its_folder(self):
        sibling = self.dir / "http"
        sibling.mkdir()
        (sibling / "Rattle.json").write_text(json.dumps(
            {"name": "http", "version": "0.1.0", "crates": {"http": {"path": "."}},
             "requires": {"ascii": "0.2.0"}}), encoding="utf-8")
        write_program(self.prog, {"http": {"version": "0.1.0", "path": "../http"}})
        graph = metadata(str(self.prog))
        http = node(graph, "http")
        self.assertEqual(http["status"], "path")
        self.assertEqual(http["local_path"], sibling.resolve().as_posix())
        self.assertEqual(http["source"], {"kind": "path", "path": "../http"})
        self.assertEqual(http["dependencies"], [
            {"name": "ascii", "req": "0.2.0", "found": False, "compatible": False}])

    def test_a_manifest_that_names_another_package_is_refused_as_data(self):
        _, digest = write_archive(self.cache, "other", "0.1.0")
        (self.cache / "http-0.1.0.zip").write_bytes((self.cache / "other-0.1.0.zip").read_bytes())
        write_program(self.prog, {"http": entry("0.1.0", digest, "http")})
        graph = metadata(str(self.prog), "--archives", str(self.cache))
        self.assertEqual(node(graph, "http")["status"], "unreadable")
        self.assertIsNone(node(graph, "http")["dependencies"])
        self.assertIn("other", graph["problems"][0]["message"])

    def test_a_package_folder_is_the_root_package(self):
        (self.prog / "Rattle.json").write_text(json.dumps(
            {"name": "app", "version": "1.2.3", "rattle": "abc", "requires": {"http": "0.2.0"},
             "crates": {"app": {"path": "."}}, "packages": {
                 "http": entry("0.1.5", "ab" * 32, "http")}}), encoding="utf-8")
        graph = metadata(str(self.prog))
        package = graph["root"]["package"]
        self.assertEqual((package["name"], package["version"], package["crates"],
                          package["rattle"]), ("app", "1.2.3", ["app"], "abc"))
        self.assertEqual(graph["root"]["dependencies"], [
            {"name": "http", "req": "0.2.0", "found": True, "compatible": False}])

    def test_without_requires_every_package_is_a_direct_dependency(self):
        write_program(self.prog, {"b": entry("0.1.0", "ab" * 32, "b"),
                                  "a": entry("0.1.0", "cd" * 32, "a")})
        graph = metadata(str(self.prog))
        self.assertEqual([d["name"] for d in graph["root"]["dependencies"]], ["a", "b"])
        self.assertTrue(all(d["req"] is None for d in graph["root"]["dependencies"]))

    def test_the_folder_defaults_to_the_current_one(self):
        write_program(self.prog, {"a": entry("0.1.0", "ab" * 32, "a")})
        with _cwd(self.prog):
            graph = metadata()
        self.assertEqual(node(graph, "a")["version"], "0.1.0")

    def test_a_rattle_toml_package_is_read_like_pack_does(self):
        (self.prog / "rattle.toml").write_text('[package]\nname = "app"\nversion = "0.3.0"\n')
        package = metadata(str(self.prog))["root"]["package"]
        self.assertEqual((package["name"], package["version"]), ("app", "0.3.0"))

    def test_a_rattle_toml_that_is_not_valid_toml_is_refused(self):
        (self.prog / "rattle.toml").write_text("[package\nname = \"app\"\n", encoding="utf-8")
        code, _, err = run_cargo_rattle("metadata", str(self.prog))
        self.assertEqual(code, 1)
        self.assertIn("rattle.toml cannot be read as TOML", err)
        self.assertNotIn("Traceback", err)

    def test_refusals(self):
        for what, setup in (
                ("no Rattle.json", lambda: None),
                ("not valid JSON", lambda: (self.prog / "Rattle.json").write_text("{")),
                ("an entry without a version", lambda: write_program(self.prog, {"a": {}})),
                ("`packages` has to be an object", lambda: write_program(self.prog, [])),
        ):
            with self.subTest(what):
                for f in self.prog.iterdir():
                    f.unlink()
                setup()
                code, _, err = run_cargo_rattle("metadata", str(self.prog))
                self.assertEqual(code, 1)
                self.assertIn("cargo rattle:", err)
        code, _, err = run_cargo_rattle("metadata", str(self.dir / "nowhere"))
        self.assertEqual(code, 1)
        self.assertIn("is not a folder", err)

    def test_version_satisfies_follows_the_rfc(self):
        ok = cargo_rattle.version_satisfies
        self.assertTrue(ok("0.2.0", "0.2.0"))
        self.assertTrue(ok("0.2.9", "0.2.1"))
        self.assertFalse(ok("0.3.0", "0.2.0"), "same first two when the first is 0")
        self.assertFalse(ok("0.2.0", "0.2.1"), "too old")
        self.assertTrue(ok("1.5.0", "1.2.0"))
        self.assertFalse(ok("2.0.0", "1.2.0"), "same first number")
        self.assertIsNone(ok("1.x", "1.0.0"))


if __name__ == "__main__":
    unittest.main()
