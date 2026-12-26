# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle toolchain`, `+NAME` and rattle-toolchain.toml.

No test runs a compiler or opens a connection: a toolchain here is a folder with a stand-in
`rattle` and `std/std.rti`, downloads come from a fake, and ~/.rattle is a folder of the test.

Run: python3 -m unittest discover -s tests -v
"""

import contextlib
import hashlib
import io
import json
import os
import tarfile
import tempfile
import unittest
import urllib.request
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, cargo_rattle, no_compiler_around, run_cargo_rattle

FILES = (("rattle", b"#!/bin/sh\necho one\n", 0o755), ("std/std.rti", b"std", 0o644))


def tar(entries, mode="w:gz"):
    """An archive of (name, bytes, mode) files, or of ready TarInfo entries."""
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode=mode) as archive:
        for entry in entries:
            if isinstance(entry, tarfile.TarInfo):
                archive.addfile(entry)
                continue
            name, data, bits = entry
            info = tarfile.TarInfo(name)
            info.size, info.mode = len(data), bits
            archive.addfile(info, io.BytesIO(data))
    return out.getvalue()


def special(name, kind, target=""):
    info = tarfile.TarInfo(name)
    info.type, info.linkname = kind, target
    return info


class Case(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.base = Path(folder.name).resolve()
        self.home = self.base / "home" / ".rattle"
        self.work = self.base / "work"
        self.work.mkdir()
        for patch in (mock.patch.object(cargo_rattle, "_toolchains_home", lambda: self.home),
                      mock.patch.object(urllib.request, "build_opener", self.opener),
                      mock.patch.dict(os.environ)):
            patch.start()
            self.addCleanup(patch.stop)
        os.environ.pop("RATTLE_COMPILER", None)
        self.served = {}

    def opener(self, *handlers):
        self.assertEqual(handlers, (cargo_rattle._Redirects,))
        test = self

        class Opener:
            def open(self, request, timeout):
                if request.full_url not in test.served:
                    raise AssertionError("opened a connection to " + request.full_url)
                return contextlib.closing(io.BytesIO(test.served[request.full_url]))
        return Opener()

    def run_in(self, *argv, code=0, cwd=None):
        with _cwd(cwd or self.work):
            got, out, err = run_cargo_rattle(*argv)
        self.assertEqual(got, code, out + err)
        return out if code == 0 else err

    def tc(self, *argv, **how):
        return self.run_in("toolchain", *argv, **how)

    def archive(self, entries=FILES, name="c.tar.gz", mode="w:gz"):
        path = self.base / name
        path.write_bytes(tar(entries, mode))
        return str(path), hashlib.sha256(path.read_bytes()).hexdigest()

    def install(self, name="one", entries=FILES, *extra, code=0):
        path, sha = self.archive(entries)
        return self.tc("install", name, path, "--sha256", sha, *extra, code=code)

    def folder(self, name="one"):
        return self.home / "toolchains" / name

    def built(self, name="built"):
        folder = self.base / name
        (folder / "std").mkdir(parents=True)
        for file, data, bits in FILES:
            (folder / file).write_bytes(data)
            os.chmod(folder / file, bits)
        return folder

    def pin(self, text, folder=None):
        (folder or self.work).joinpath("rattle-toolchain.toml").write_text(text)

    def left_over(self):
        """What a refused install left in the toolchains folder."""
        folder = self.home / "toolchains"
        return sorted(p.name for p in folder.iterdir()) if folder.is_dir() else []


class Install(Case):
    def test_an_archive_becomes_a_toolchain_and_the_first_one_the_default(self):
        out = self.install()
        self.assertIn("one is the default now", out)
        self.assertEqual((self.folder() / "std/std.rti").read_bytes(), b"std")
        if os.name != "nt":
            self.assertEqual((self.folder() / "rattle").stat().st_mode & 0o777, 0o755)
            self.assertEqual((self.folder() / "std/std.rti").stat().st_mode & 0o777, 0o644)
        self.assertEqual(self.left_over(), ["one"])
        self.assertNotIn("default", self.install("two"))
        self.assertEqual(self.tc("list"), "one (default)\ntwo\n")

    def test_one_top_folder_and_the_other_compressions_work(self):
        inside = [("rattle-1/" + n, d, b) for n, d, b in FILES]
        for name, mode in (("a", "w:xz"), ("b", "w:bz2"), ("c", "w:gz")):
            path, sha = self.archive(inside, name, mode)
            self.tc("install", name, path, "--sha256", sha)
            self.assertTrue((self.folder(name) / "rattle").is_file())

    def test_the_attribute_files_of_macos_tar_are_left_out(self):
        self.install("one", [("._c", b"x", 0o644), *[("c/" + n, d, b) for n, d, b in FILES],
                             ("c/std/._std.rti", b"x", 0o644)])
        found = sorted(p.name for p in self.folder().rglob("*") if p.is_file())
        self.assertEqual(found, [".rattle-toolchain.json", "rattle", "std.rti"])

    def test_another_sha256_installs_nothing(self):
        path, sha = self.archive()
        err = self.tc("install", "one", path, "--sha256", "0" * 64, code=1)
        self.assertIn("has the sha256 " + sha, err)
        self.assertEqual(self.left_over(), [])

    def test_the_sha256_is_required_and_has_one_spelling(self):
        path, sha = self.archive()
        self.assertIn("--sha256 is required", self.tc("install", "one", path, code=1))
        for bad in (sha.upper().replace("0", "A"), sha[:-1], "sha256:" + sha):
            self.assertIn("64 digits", self.tc("install", "one", path, "--sha256", bad, code=1))

    def test_an_entry_outside_the_folder_a_link_or_a_double_is_refused(self):
        bad = {
            "up": ("../rattle", b"x", 0o755), "root": ("/tmp/rattle", b"x", 0o755),
            "inner": ("std/../../x", b"x", 0o644), "back": ("std\\x", b"x", 0o644),
            "drive": ("C:x", b"x", 0o644), "line": ("a\nb", b"x", 0o644),
            "twice": ("RATTLE", b"x", 0o755),
            "symlink": special("std/l", tarfile.SYMTYPE, "/etc"),
            "hardlink": special("std/l", tarfile.LNKTYPE, "rattle"),
            "fifo": special("std/l", tarfile.FIFOTYPE),
        }
        for what, entry in bad.items():
            with self.subTest(what):
                err = self.install("one", [*FILES, entry], code=1)
                self.assertIn("nothing was installed", err)
                self.assertRegex(err, "not allowed|not a plain file|there twice")
                self.assertEqual(self.left_over(), [])
        self.assertFalse((self.base / "x").exists())

    def test_an_archive_with_no_compiler_or_none_at_all_is_refused(self):
        for entries in (FILES[:1], FILES[1:], [("rattle", b"", 0o644), FILES[1]], []):
            if os.name == "nt" and len(entries) == 2:
                continue  # Windows has no executable bit
            self.assertIn("holds no compiler", self.install("one", entries, code=1))
        path = self.base / "junk"
        path.write_bytes(b"not a tar")
        sha = hashlib.sha256(b"not a tar").hexdigest()
        self.assertIn("cannot be unpacked", self.tc("install", "one", str(path), "--sha256", sha, code=1))
        cut = self.base / "cut"
        cut.write_bytes(tar([*FILES, ("std/big", os.urandom(200_000), 0o644)])[:100_000])
        sha = hashlib.sha256(cut.read_bytes()).hexdigest()
        self.assertIn("cannot be unpacked", self.tc("install", "one", str(cut), "--sha256", sha, code=1))
        self.assertEqual(self.left_over(), [])

    def test_the_limits_on_entries_and_bytes(self):
        for limit, value in (("MOST_TOOLCHAIN_ENTRIES", 1), ("MOST_TOOLCHAIN_UNPACKED", 5)):
            with self.subTest(limit), mock.patch.object(cargo_rattle, limit, value):
                self.assertIn("it has more than", self.install(code=1))

    def test_force_replaces_and_a_refused_one_keeps_the_old(self):
        self.install()
        new = [("rattle", b"two", 0o755), FILES[1]]
        self.assertIn("installed already", self.install("one", new, code=1))
        self.install("one", FILES[:1], "--force", code=1)
        self.assertEqual((self.folder() / "rattle").read_bytes(), FILES[0][1])
        self.install("one", new, "--force")
        self.assertEqual((self.folder() / "rattle").read_bytes(), b"two")
        self.assertEqual(self.left_over(), ["one"])

    def test_force_over_a_link_leaves_the_linked_folder(self):
        built = self.built()
        self.tc("link", "one", str(built))
        self.install("one", FILES, "--force")
        self.assertFalse(self.folder().is_symlink())
        self.assertTrue((built / "rattle").is_file())

    def test_a_name_that_is_a_path_is_refused_everywhere(self):
        path, sha = self.archive()
        for bad in ("..", ".x", "a/b", "a\\b", "", "a.", "nul", "con.1", "x" * 65, "a b", "-x"):
            for argv in (("install", "--sha256", sha, "--", bad, path), ("uninstall", "--", bad),
                         ("default", "--", bad), ("link", "--", bad, str(self.base))):
                with self.subTest(argv=argv):
                    self.assertIn("cannot name a toolchain", self.tc(*argv, code=1))
        self.assertIn("cannot name", self.run_in("+../x", "toolchain", "show", code=1))

    def test_only_https_is_downloaded_and_the_size_has_a_limit(self):
        data = tar(FILES)
        sha = hashlib.sha256(data).hexdigest()
        url = "https://example.org/c.tar.gz"
        self.served[url] = data
        self.tc("install", "one", url, "--sha256", sha)
        record = json.loads((self.folder() / ".rattle-toolchain.json").read_text())
        self.assertEqual(record, {"format_version": 1, "sha256": sha, "source": url})
        self.assertIn("has to start with https://", self.tc(
            "install", "two", "http://example.org/c.tar.gz", "--sha256", sha, code=1))
        with mock.patch.object(cargo_rattle, "MOST_TOOLCHAIN_ARCHIVE", len(data) - 1):
            self.assertIn("dl-too-big", self.tc("install", "two", url, "--sha256", sha, code=1))
        self.assertEqual(self.left_over(), ["one"])

    def test_a_name_alone_says_that_no_compiler_is_published(self):
        self.assertIn("no compiler is published by name yet", self.tc("install", "stable", code=1))


class LinkAndRemove(Case):
    def test_a_link_is_used_and_its_removal_keeps_the_folder(self):
        built = self.built()
        self.tc("link", "dev", str(built))
        self.assertEqual(self.tc("list"), "dev -> %s\n" % built)
        self.assertEqual(self.run_in("+dev", "toolchain", "which"), "%s\n" % (built / "rattle"))
        self.assertIn("installed already", self.tc("link", "dev", str(built), code=1))
        self.tc("uninstall", "dev")
        self.assertTrue((built / "rattle").is_file())
        self.assertEqual(self.tc("list"), "no installed toolchains\n")

    def test_a_folder_with_no_compiler_is_not_linked(self):
        self.assertIn("is not a compiler package", self.tc("link", "dev", str(self.work), code=1))

    def test_uninstall_removes_all_or_none_and_clears_the_default(self):
        self.install()
        self.install("two")
        self.assertIn("not installed: three", self.tc("uninstall", "one", "three", code=1))
        self.assertEqual(self.left_over(), ["one", "two"])
        self.tc("uninstall", "one")
        self.assertEqual(self.left_over(), ["two"])
        self.assertIn("no default toolchain", self.tc("default", code=1))

    def test_a_link_whose_folder_is_gone_can_be_removed(self):
        built = self.built()
        self.tc("link", "dev", str(built))
        built.rename(self.base / "moved")
        self.assertIn("is not installed", self.run_in("+dev", "toolchain", "show", code=1))
        self.tc("uninstall", "dev")
        self.assertEqual(self.left_over(), [])


class Choose(Case):
    def setUp(self):
        super().setUp()
        for name in ("one", "two", "three"):
            self.install(name)

    def shown(self, *plus, cwd=None):
        return self.run_in(*plus, "toolchain", "show", cwd=cwd).split(" ")[0].strip()

    def test_the_order_is_plus_the_environment_the_file_the_default(self):
        inner = self.work / "a" / "b"
        inner.mkdir(parents=True)
        self.assertEqual(self.shown(cwd=inner), "one")
        self.pin('[toolchain]\nchannel = "two"\n')
        self.assertEqual(self.shown(cwd=inner), "two")
        self.pin('[toolchain]\nchannel = "three"\n', inner.parent)
        self.assertEqual(self.shown(cwd=inner), "three")
        os.environ["RATTLE_COMPILER"] = str(self.built())
        self.assertEqual(self.shown(cwd=inner), str(self.base / "built"))
        self.assertEqual(self.shown("+two", cwd=inner), "two")
        self.assertEqual(cargo_rattle.locate_compiler(None).exe.parent, self.folder("two"))

    def test_a_plus_lasts_for_one_run(self):
        self.shown("+two")
        self.assertEqual(self.shown(), "one")

    def test_the_commands_that_build_use_it_and_compiler_wins(self):
        self.tc("default", "two")
        with _cwd(self.work):
            self.assertEqual(cargo_rattle.locate_compiler(None).exe.parent, self.folder("two"))
            self.assertEqual(cargo_rattle.locate_compiler(str(self.folder("three"))).exe.parent,
                             self.folder("three"))
        self.assertIn("give one", self.run_in("+one", "bench", "--compiler", "x", code=1))

    def test_no_choice_is_no_compiler(self):
        self.tc("uninstall", "one")
        with _cwd(self.work), no_compiler_around():
            self.assertIsNone(cargo_rattle.locate_compiler(None))
        self.assertIn("no toolchain is chosen", self.tc("show", code=1))

    def test_a_missing_toolchain_is_named_and_not_replaced_by_the_default(self):
        self.pin('[toolchain]\nchannel = "four"\n')
        err = self.tc("show", code=1)
        self.assertIn("four", err)
        self.assertIn("rattle-toolchain.toml", err)
        self.assertIn("four", self.run_in("+four", "toolchain", "which", code=1))
        self.assertIn("is not installed", self.tc("default", "four", code=1))


class Pin(Case):
    URL = "https://example.org/c.tar.gz"

    def setUp(self):
        super().setUp()
        self.served[self.URL] = tar(FILES)
        self.sha = hashlib.sha256(self.served[self.URL]).hexdigest()
        self.text = '[toolchain]\nchannel = "one"\nurl = "%s"\nsha256 = "%s"\n' % (self.URL, self.sha)

    def test_install_takes_the_pin_and_a_second_run_does_nothing(self):
        self.pin(self.text)
        self.assertIn("toolchain install", self.tc("show", code=1))
        self.tc("install")
        self.assertIn("one (", self.tc("show"))
        self.served.clear()
        self.assertIn("unchanged", self.tc("install"))

    def test_a_toolchain_with_another_sha256_is_not_used_for_the_pin(self):
        self.install("one", [("rattle", b"other", 0o755), FILES[1]])
        self.pin(self.text)
        self.assertIn("wants the toolchain one with the sha256", self.tc("which", code=1))
        self.assertIn("installed already", self.tc("install", code=1))
        self.tc("install", "--force")
        self.tc("which")

    def test_a_linked_toolchain_has_no_sha256_to_match(self):
        self.tc("link", "one", str(self.built()))
        self.pin(self.text)
        self.assertIn("was linked", self.tc("which", code=1))
        self.assertEqual(self.run_in("+one", "toolchain", "show").split()[0], "one")

    def test_a_file_that_is_wrong_is_refused(self):
        for text, why in (
                ("channel = 'one'", "one table"), ("[toolchain]\n", "no channel"),
                ("[toolchain]\nchannel = 1", "cannot name"),
                ("[toolchain]\nchannel = 'one'\ntargets = []", "is not supported"),
                ("[toolchain]\nchannel = 'one'\nsha256 = 'x'", "64 digits"),
                ("[toolchain]\nchannel = 'one'\nurl = 'https://a.b/c'", "with the sha256"),
                (self.text.replace("https", "http"), "https:// address"),
                ("[toolchain", "cannot be read")):
            with self.subTest(text):
                self.pin(text)
                self.assertIn(why, self.tc("show", code=1))
        self.assertEqual(self.left_over(), [])

    def test_install_with_no_pin_or_no_url_says_what_is_missing(self):
        self.assertIn("no rattle-toolchain.toml", self.tc("install", code=1))
        self.pin('[toolchain]\nchannel = "one"\n')
        self.assertIn("no url to install it from", self.tc("install", code=1))

    def test_a_pin_stops_only_a_command_that_needs_a_compiler(self):
        self.pin(self.text)
        (self.work / "Rattle.json").write_text(json.dumps(
            {"name": "tiny", "version": "0.1.0", "crates": {"tiny": {"path": ".", "deps": []}}}))
        (self.work / "src").mkdir()
        source = self.work / "src" / "lib.rt"
        source.write_text("pub fn f() {}\n")
        self.run_in("test", "--doc")
        source.write_text("/// ```\n/// tiny::f();\n/// ```\npub fn f() {}\n")
        self.assertIn("is not installed", self.run_in("test", "--doc", code=1))


class Settings(Case):
    def test_a_settings_file_with_something_else_is_never_replaced(self):
        self.install()
        settings = self.home / "settings.toml"
        self.assertEqual(settings.read_text(), 'default_toolchain = "one"\n')
        settings.write_text('default_toolchain = "one"\nprofile = "x"\n')
        self.assertIn("does not know", self.tc("default", "one", code=1))
        self.assertIn("profile", settings.read_text())


if __name__ == "__main__":
    unittest.main()
