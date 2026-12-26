# Copyright 2026 Zdgsd
# SPDX-License-Identifier: Apache-2.0

"""Tests for the cargo rattle command half: packing, adding, proof-status.

The fetch half (rattle/bazel/crates.bzl) checks hashes at build time; these
tests cover the paths that can fail quietly outside Bazel: a malformed
archive, a missing manifest, a bad name, and the checksum `add` writes.

Run: python3 -m unittest discover -s tests -v
"""

import contextlib
import hashlib
import importlib.machinery
import importlib.util
import io
import json
import nturl2path
import os
import tempfile
import unittest
import unittest.mock
import zipfile
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "cargo-rattle"
LOADER = importlib.machinery.SourceFileLoader("cargo_rattle", str(SCRIPT))
SPEC = importlib.util.spec_from_loader(LOADER.name, LOADER)
assert SPEC is not None and SPEC.loader is not None
cargo_rattle = importlib.util.module_from_spec(SPEC)
LOADER.exec_module(cargo_rattle)
# No test may see the toolchains of whoever runs it (test_toolchain.py sets a folder of its own).
cargo_rattle._toolchains_home = lambda: SCRIPT.parent / "no-such-home" / ".rattle"


def run_cargo_rattle(*argv, by_cargo=True):
    """Run main() with argv; return (exit_code, stdout, stderr).

    exit_code 0 means success, 1 means a `die()` refusal (the script's
    SystemExit path), and a missing SystemExit means success without exit.
    """
    old_argv = cargo_rattle.sys.argv
    old_cwd = os.getcwd()
    out, err = io.StringIO(), io.StringIO()
    code = 0
    try:
        cargo_rattle.sys.argv = ["cargo-rattle", *(["rattle"] if by_cargo else []), *argv]
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            cargo_rattle.main()
    except SystemExit as e:
        # die() is sys.exit("cargo rattle: ..."): the message IS the code, and a
        # string code means exit status 1. Fold it into err so tests read it.
        if isinstance(e.code, str):
            err.write(e.code + "\n")
            code = 1
        elif e.code is not None:
            code = e.code
    finally:
        cargo_rattle.sys.argv = old_argv
        os.chdir(old_cwd)
    return code, out.getvalue(), err.getvalue()


@contextlib.contextmanager
def no_compiler_around():
    """No variable, folder of PATH or folder of a downloaded package supplies a compiler here, whoever runs this."""
    with tempfile.TemporaryDirectory() as home, unittest.mock.patch.object(Path, "home", return_value=Path(home)), \
            unittest.mock.patch.dict(os.environ, {"PATH": ""}):
        for name in ("RATTLE_COMPILER", "RATTLE_STD"):
            os.environ.pop(name, None)
        yield


def _cwd(folder: Path):
    """os.chdir for tests; returns a context manager that restores the cwd."""
    @contextlib.contextmanager
    def _ctx():
        old = os.getcwd()
        os.chdir(folder)
        try:
            yield
        finally:
            os.chdir(old)
    return _ctx()


def make_package(root: Path, *, name: str = "demo", version: str = "0.1.0",
                 with_manifest: bool = True) -> Path:
    """A minimal package folder: src/lib.rt, optional Rattle.json."""
    (root / "src").mkdir(parents=True, exist_ok=True)
    (root / "src" / "lib.rt").write_text("pub fn answer() -> u32 { 42 }\n",
                                         encoding="utf-8")
    if with_manifest:
        (root / "Rattle.json").write_text(
            json.dumps({"name": name, "version": version,
                        "crates": {name: {"path": "."}}}) + "\n",
            encoding="utf-8")
    return root


class PackTests(unittest.TestCase):
    def test_pack_writes_archive_with_manifest_and_sha256(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            with _cwd(folder):
                code, out, _ = run_cargo_rattle("pack")
            self.assertEqual(code, 0, out)
            self.assertIn("demo-0.1.0.zip", out)
            archive = folder / "demo-0.1.0.zip"
            self.assertTrue(archive.exists())
            with zipfile.ZipFile(archive) as z:
                names = z.namelist()
                self.assertIn("demo-0.1.0/Rattle.json", names)
                self.assertIn("demo-0.1.0/src/lib.rt", names)
                manifest = json.loads(z.read("demo-0.1.0/Rattle.json"))
            self.assertEqual(manifest["name"], "demo")
            self.assertEqual(manifest["version"], "0.1.0")

    def test_runs_the_same_by_hand_as_through_cargo(self):
        # Cargo runs `cargo-rattle rattle pack` for `cargo rattle pack`; by
        # hand it is `cargo-rattle pack`. Both must make the same archive.
        for by_cargo in (True, False):
            with tempfile.TemporaryDirectory() as directory:
                folder = make_package(Path(directory) / "pkg")
                with _cwd(folder):
                    code, out, _ = run_cargo_rattle("pack", by_cargo=by_cargo)
                self.assertEqual(code, 0, out)
                self.assertTrue((folder / "demo-0.1.0.zip").exists(), by_cargo)

    def test_pack_never_puts_an_archive_inside_itself(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            (folder / "demo-0.0.9.zip").write_bytes(b"an older archive")
            with _cwd(folder):
                self.assertEqual(run_cargo_rattle("pack")[0], 0)
                code, out, _ = run_cargo_rattle("pack", ".")
            self.assertEqual(code, 0, out)
            with zipfile.ZipFile(folder / "demo-0.1.0.zip") as z:
                names = z.namelist()
            self.assertEqual(
                sorted(names), ["demo-0.1.0/Rattle.json", "demo-0.1.0/src/lib.rt"])

    def test_pack_excludes_build_wiring_and_git(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            (folder / "BUILD.bazel").write_text('rattle_library(name = "demo")\n')
            (folder / ".git").mkdir()
            (folder / ".git" / "config").write_text("x = 1\n")
            (folder / "helper.bzl").write_text("# wiring\n")
            with _cwd(folder):
                code, _, _ = run_cargo_rattle("pack")
            self.assertEqual(code, 0)
            with zipfile.ZipFile(folder / "demo-0.1.0.zip") as z:
                names = z.namelist()
            self.assertNotIn("demo-0.1.0/BUILD.bazel", names)
            self.assertNotIn("demo-0.1.0/helper.bzl", names)
            self.assertFalse(any(n.startswith("demo-0.1.0/.git/") for n in names))

    def test_pack_gives_the_same_bytes_whatever_the_times_and_modes(self):
        # A fresh checkout has new file times, and a mode that another system
        # lacks. The archive you upload has to be the one that `publish --submit`
        # packs again, so none of that may reach the bytes.
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            (folder / "README.md").write_text("# demo\n")
            with _cwd(folder):
                run_cargo_rattle("pack")
                first = (folder / "demo-0.1.0.zip").read_bytes()
                for path in (folder / "src" / "lib.rt", folder / "README.md"):
                    os.utime(path, (1_000_000_000, 1_000_000_000))
                    os.chmod(path, 0o755)
                run_cargo_rattle("pack")
                second = (folder / "demo-0.1.0.zip").read_bytes()
            self.assertEqual(hashlib.sha256(first).hexdigest(), hashlib.sha256(second).hexdigest())
            with zipfile.ZipFile(folder / "demo-0.1.0.zip") as z:
                for info in z.infolist():
                    self.assertEqual(info.date_time, (1980, 1, 1, 0, 0, 0), info.filename)
                    self.assertEqual(info.external_attr >> 16, 0o644, info.filename)
                    self.assertEqual(info.create_system, 3, info.filename)

    def test_pack_lists_the_files_in_the_order_of_their_names(self):
        # Windows sorts paths without regard to case, so sorting the paths made
        # another archive there than on Linux and macOS. The order is the names'.
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            for name in ("README.md", "alpha.txt", "Zeta.txt", "src/wire.rt", "src/wire/a.rt"):
                (folder / name).parent.mkdir(parents=True, exist_ok=True)
                (folder / name).write_text("x\n")
            with _cwd(folder):
                run_cargo_rattle("pack")
            with zipfile.ZipFile(folder / "demo-0.1.0.zip") as z:
                names = z.namelist()
            self.assertEqual(names[0], "demo-0.1.0/Rattle.json")
            self.assertEqual(names[1:], [
                "demo-0.1.0/README.md", "demo-0.1.0/Zeta.txt", "demo-0.1.0/alpha.txt",
                "demo-0.1.0/src/lib.rt", "demo-0.1.0/src/wire.rt", "demo-0.1.0/src/wire/a.rt"])

    def test_pack_counts_the_stored_size_against_the_cap(self):
        # Files are stored, not deflated, so a folder that deflates to almost
        # nothing still makes an archive as big as its files. The cap is on that.
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            (folder / "src" / "zeros.rt").write_bytes(b"0" * 5000)
            old, cargo_rattle.MOST_BYTES = cargo_rattle.MOST_BYTES, 3000
            try:
                with _cwd(folder):
                    code, _, err = run_cargo_rattle("pack")
            finally:
                cargo_rattle.MOST_BYTES = old
            self.assertEqual(code, 1)
            self.assertIn("a package can have 3000", err)

    def test_pack_refuses_a_manifest_that_is_not_valid_json(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            (folder / "Rattle.json").write_text("{", encoding="utf-8")
            with _cwd(folder):
                code, out, err = run_cargo_rattle("pack")
            self.assertEqual(code, 1)
            self.assertIn("is not valid JSON", err)
            self.assertNotIn("Traceback", err)

    def test_pack_refuses_a_manifest_that_is_not_a_json_object(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            (folder / "Rattle.json").write_text("[]", encoding="utf-8")
            with _cwd(folder):
                code, out, err = run_cargo_rattle("pack")
            self.assertEqual(code, 1)
            self.assertIn("is not a JSON object", err)
            self.assertNotIn("Traceback", err)

    def test_pack_stores_the_files_so_that_no_zlib_reaches_the_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg")
            with _cwd(folder):
                run_cargo_rattle("pack")
            with zipfile.ZipFile(folder / "demo-0.1.0.zip") as z:
                for info in z.infolist():
                    self.assertEqual(info.compress_type, zipfile.ZIP_STORED, info.filename)
                    self.assertEqual(info.file_size, info.compress_size, info.filename)

    def test_pack_synthesises_manifest_from_rattle_toml(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg", with_manifest=False)
            (folder / "BUILD.bazel").write_text('rattle_library(name = "demo")\n')
            (folder / "rattle.toml").write_text(
                '[package]\nname = "demo"\nversion = "0.2.0"\n')
            with _cwd(folder):
                code, out, _ = run_cargo_rattle("pack")
            self.assertEqual(code, 0, out)
            self.assertIn("synthesised", out)
            with zipfile.ZipFile(folder / "demo-0.2.0.zip") as z:
                manifest = json.loads(z.read("demo-0.2.0/Rattle.json"))
            self.assertEqual(manifest["version"], "0.2.0")
            self.assertEqual(list(manifest["crates"]), ["demo"])

    def test_pack_refuses_a_rattle_toml_that_is_not_valid_toml(self):
        for text in ("[package\nname = \"demo\"\n", b"[package]\nname = \"\xff\"\n"):
            with self.subTest(text=text), tempfile.TemporaryDirectory() as directory:
                folder = make_package(Path(directory) / "pkg", with_manifest=False)
                if isinstance(text, bytes):
                    (folder / "rattle.toml").write_bytes(text)
                else:
                    (folder / "rattle.toml").write_text(text, encoding="utf-8")
                with _cwd(folder):
                    code, out, err = run_cargo_rattle("pack")
                self.assertEqual(code, 1)
                self.assertIn("rattle.toml cannot be read as TOML", err)
                self.assertNotIn("Traceback", err)
                self.assertEqual(list(folder.glob("*.zip")), [])

    def test_pack_refuses_a_rattle_toml_whose_package_is_not_a_table(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg", with_manifest=False)
            (folder / "rattle.toml").write_text("package = 5\n", encoding="utf-8")
            with _cwd(folder):
                code, out, err = run_cargo_rattle("pack")
            self.assertEqual(code, 1)
            self.assertIn("`package` of", err)
            self.assertNotIn("Traceback", err)

    def test_pack_refuses_a_package_name_that_is_not_text(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg", with_manifest=False)
            (folder / "rattle.toml").write_text("[package]\nname = 5\n", encoding="utf-8")
            with _cwd(folder):
                code, out, err = run_cargo_rattle("pack")
            self.assertEqual(code, 1)
            self.assertIn("`package.name` of", err)
            self.assertNotIn("Traceback", err)

    def test_pack_refuses_a_falsy_name_or_version_that_is_not_text(self):
        for key, value, before in (("name", "0", ""), ("name", "false", ""),
                                   ("version", "0", 'name = "demo"\n'),
                                   ("version", "false", 'name = "demo"\n')):
            with self.subTest(key=key, value=value), tempfile.TemporaryDirectory() as directory:
                folder = make_package(Path(directory) / "pkg", with_manifest=False)
                (folder / "rattle.toml").write_text(
                    "[package]\n%s%s = %s\n" % (before, key, value), encoding="utf-8")
                with _cwd(folder):
                    code, out, err = run_cargo_rattle("pack")
                self.assertEqual(code, 1)
                self.assertIn("`package.%s` of" % key, err)
                self.assertNotIn("Traceback", err)

    def test_pack_refuses_a_non_package_name(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg", name="Bad-Name")
            with _cwd(folder):
                code, out, err = run_cargo_rattle("pack")
            self.assertEqual(code, 1)
            self.assertIn("not a package name", err)
            self.assertFalse((folder / "Bad-Name-0.1.0.zip").exists())

    def test_pack_reads_a_utf8_build_file_on_any_locale(self):
        # Windows reads text in the ANSI code page unless told otherwise; the
        # byte 0x81 of "\u00c1" is undefined in cp1252, so that read raised.
        with tempfile.TemporaryDirectory() as directory:
            folder = make_package(Path(directory) / "pkg", with_manifest=False)
            (folder / "BUILD.bazel").write_bytes(
                '# \u00c1rvizt\u0171r\u0151\nrattle_library(name = "demo")\n'.encode("utf-8"))
            (folder / "rattle.toml").write_text(
                '[package]\nname = "demo"\n', encoding="utf-8")
            with _cwd(folder):
                code, out, err = run_cargo_rattle("pack")
            self.assertEqual(code, 0, err)


class AddTests(unittest.TestCase):
    def _pack(self, folder: Path) -> Path:
        """Pack a folder and return the archive path."""
        with _cwd(folder):
            code, _, _ = run_cargo_rattle("pack")
        self.assertEqual(code, 0)
        return folder / "demo-0.1.0.zip"

    def test_add_writes_entry_and_rechecks_sha256(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = self._pack(make_package(root / "pkg"))
            program = root / "program"
            program.mkdir()
            with _cwd(program):
                code, out, _ = run_cargo_rattle("add", archive.as_uri())
            self.assertEqual(code, 0, out)
            entry = json.loads((program / "Rattle.json").read_text())
            dep = entry["packages"]["demo"]
            expected = hashlib.sha256(archive.read_bytes()).hexdigest()
            self.assertEqual(dep["sha256"], expected)
            self.assertEqual(dep["version"], "0.1.0")

    def test_add_refuses_a_non_zip(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            bad = root / "bad.zip"
            bad.write_bytes(b"not a zip at all")
            with _cwd(root):
                code, out, err = run_cargo_rattle("add", bad.as_uri())
            self.assertEqual(code, 1)
            self.assertIn("not a zip archive", err)

    def test_add_refuses_an_archive_without_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            bare = root / "bare.zip"
            with zipfile.ZipFile(bare, "w") as z:
                z.writestr("bare-0.1.0/src/lib.rt", "pub fn f() -> u32 { 1 }\n")
            with _cwd(root):
                code, out, err = run_cargo_rattle("add", bare.as_uri())
            self.assertEqual(code, 1)
            self.assertIn("refused (manifest-missing)", err)

    def test_add_takes_a_file_url_with_escapes(self):
        # as_uri() writes a space as %20; the old code opened the escaped name.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = self._pack(make_package(root / "a pkg"))
            self.assertIn("%20", archive.as_uri())
            program = root / "program"
            program.mkdir()
            with _cwd(program):
                code, out, err = run_cargo_rattle("add", archive.as_uri())
            self.assertEqual(code, 0, err)

    def test_file_url_path_turns_a_windows_drive_url_into_a_drive_path(self):
        # Runs on every OS: the Windows rule is borrowed from nturl2path.
        with unittest.mock.patch.object(
                cargo_rattle.urllib.request, "url2pathname", nturl2path.url2pathname):
            self.assertEqual(
                cargo_rattle.file_url_path("file:///C:/Users/a%20b/p.zip"),
                "C:\\Users\\a b\\p.zip")

    def test_add_writes_the_program_manifest_with_unix_line_ends(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = self._pack(make_package(root / "pkg"))
            program = root / "program"
            program.mkdir()
            with _cwd(program):
                code, _, err = run_cargo_rattle("add", archive.as_uri())
            self.assertEqual(code, 0, err)
            self.assertNotIn(b"\r", (program / "Rattle.json").read_bytes())


class AddPathTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.program = self.root / "program"
        self.program.mkdir()
        self.package("tiny", "0.1.1")

    def package(self, called, version, **change):
        folder = self.root / called
        folder.mkdir(exist_ok=True)
        manifest = {"name": called, "version": version, "crates": {called: {"path": "."}}}
        manifest.update(change)
        (folder / "Rattle.json").write_text(json.dumps(manifest), encoding="utf-8")

    def add(self, *argv, code=0):
        with _cwd(self.program):
            got, out, err = run_cargo_rattle("add", *argv)
        self.assertEqual(got, code, out + err)
        return out + err

    def written(self):
        return json.loads((self.program / "Rattle.json").read_text(encoding="utf-8"))

    def test_the_entry_is_the_path_from_the_program(self):
        self.assertIn("added tiny 0.1.1 (../tiny)", self.add("--path", str(self.root / "tiny")))
        self.assertEqual(self.written(),
                         {"packages": {"tiny": {"version": "0.1.1", "path": "../tiny"}}})
        self.assertNotIn(b"\r", (self.program / "Rattle.json").read_bytes())
        self.assertIn("already", self.add("--path", "../tiny"))

    def test_it_replaces_the_archive_for_the_whole_graph_and_keeps_the_rest(self):
        url = "https://example.com/tiny-0.1.0.zip"
        self.package("user", "0.2.0", requires={"tiny": "0.1.0"})
        before = {"requires": {"user": "0.2.0"}, "packages": {
            "tiny": {"version": "0.1.0", "url": url, "sha256": "0" * 64},
            "user": {"version": "0.2.0", "path": "../user"}}}
        (self.program / "Rattle.json").write_text(json.dumps(before), encoding="utf-8")
        out = self.add("--path", "../tiny")
        self.assertIn("it replaces tiny 0.1.0 (%s)" % url, out)
        self.assertIn("to go back: cargo rattle add %s" % url, out)
        before["packages"]["tiny"] = {"version": "0.1.1", "path": "../tiny"}
        self.assertEqual(self.written(), before)
        with _cwd(self.program):
            code, tree, err = run_cargo_rattle("tree")
        self.assertEqual(code, 0, err)
        self.assertIn("tiny v0.1.1", tree)
        self.assertNotIn("0.1.0", tree)

    def test_a_folder_that_a_build_could_not_use_is_refused_and_nothing_is_written(self):
        self.package("nameless", "0.1.0", name=None)
        self.package("numbered", 1)
        self.package("dashed", "0.1.0", name="a-b")
        self.package("empty", "0.1.0", crates={})
        (self.root / "bare").mkdir()
        self.package("broken", "0.1.0")
        (self.root / "broken" / "Rattle.json").write_text("{", encoding="utf-8")
        for name, words in (("nameless", "`name`"), ("numbered", "`version`"),
                            ("dashed", "lowercase"), ("empty", "`crates`"),
                            ("bare", "no Rattle.json"), ("broken", "not valid JSON"),
                            ("absent", "no Rattle.json"), ("program", "the program itself")):
            with self.subTest(name=name):
                self.assertIn(words, self.add("--path", "../" + name, code=1))
        self.assertFalse((self.program / "Rattle.json").exists())

    def test_a_program_manifest_of_a_wrong_form_is_left_alone(self):
        for text in ("[]", '{"packages": []}', "{"):
            with self.subTest(text=text):
                (self.program / "Rattle.json").write_text(text, encoding="utf-8")
                self.add("--path", "../tiny", code=1)
                self.assertEqual((self.program / "Rattle.json").read_text(encoding="utf-8"), text)

    def members(self, **packages):
        """A workspace in which `program` is a member beside these: {name: its `packages`}."""
        for name, listed in dict(packages, program={}).items():
            (self.root / name).mkdir(exist_ok=True)
            (self.root / name / "Rattle.json").write_text(json.dumps({"packages": listed}), encoding="utf-8")
        (self.root / "Rattle.json").write_text(json.dumps(
            {"workspace": {"members": ["program", *packages]}}), encoding="utf-8")

    def locked(self):
        with _cwd(self.root):
            return run_cargo_rattle("lock", "--offline")

    def test_a_second_version_in_a_workspace_is_refused_and_names_the_member(self):
        self.package("newer", "0.2.0", name="tiny")
        url = "https://example.com/tiny-0.1.0.zip"
        for listed, words in (({"version": "0.1.1", "path": "../tiny"}, 'the member "one" has tiny 0.1.1 from tiny'),
                              ({"version": "0.2.0", "url": url, "sha256": "0" * 64},
                               'the member "one" has tiny 0.2.0 from ' + url)):
            with self.subTest(listed=listed):
                self.members(one={"tiny": listed})
                before = (self.program / "Rattle.json").read_bytes()
                out = self.add("--path", "../newer", code=1)
                self.assertIn(words, out)
                self.assertEqual((self.program / "Rattle.json").read_bytes(), before)

    def test_a_second_member_may_use_the_same_folder(self):
        self.members(one={"tiny": {"version": "0.1.1", "path": "../program/../tiny"}}, two={})
        out = self.add("--path", "../tiny")
        self.assertIn("added tiny 0.1.1 (../tiny)", out)
        self.assertNotIn("one", out)
        code, _, err = self.locked()
        self.assertEqual(code, 0, err)

    def test_a_new_version_of_a_shared_folder_goes_into_one_member_after_the_other(self):
        self.members(one={"tiny": {"version": "0.1.0", "path": "../tiny"}})
        out = self.add("--path", "../tiny")
        self.assertIn('the member "one" still has tiny 0.1.0 from tiny: add this folder there too', out)
        self.follows("one", "../tiny")

    def follows(self, member, folder):
        """The last member that has another entry takes the folder too, and the workspace locks."""
        self.assertEqual(self.locked()[0], 1)
        with _cwd(self.root / member):
            code, out, err = run_cargo_rattle("add", "--path", folder)
        self.assertEqual(code, 0, err)
        self.assertNotIn("still has", out)
        code, _, err = self.locked()
        self.assertEqual(code, 0, err)

    def test_a_package_that_two_members_share_is_replaced_in_one_after_the_other(self):
        self.package("fork", "0.1.2", name="tiny")
        shared = {"tiny": {"version": "0.1.1", "path": "../tiny"}}
        self.members(one=shared)
        (self.program / "Rattle.json").write_text(json.dumps({"packages": shared}), encoding="utf-8")
        self.assertEqual(self.locked()[0], 0)
        out = self.add("--path", "../fork")
        self.assertIn('the member "one" still has tiny 0.1.1 from tiny: add this folder there too', out)
        self.follows("one", "../fork")

    def test_one_of_url_and_path(self):
        self.assertIn("one of the two", self.add(code=1))
        self.assertIn("one of the two", self.add("file:///x.zip", "--path", "../tiny", code=1))


class ProofStatusTests(unittest.TestCase):
    def test_proof_status_requires_boolean(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for value in ('"false"', '"true"', '1', '0', '[]', '{}'):
                for args in ((), ("--json",)):
                    with self.subTest(value=value, args=args), _cwd(root):
                        (root / "rattle.toml").write_text(
                            f"[package]\nproved = {value}\n", encoding="utf-8")
                        code, out, err = run_cargo_rattle("proof-status", *args)
                        self.assertEqual(code, 1)
                        self.assertEqual(out, "")
                        self.assertIn("package.proved", err)

    def test_proof_status_refuses_a_rattle_toml_that_is_not_valid_toml(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "rattle.toml").write_text("[package\nname = \"demo\"\n", encoding="utf-8")
            with _cwd(root):
                code, out, err = run_cargo_rattle("proof-status")
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            self.assertIn("rattle.toml cannot be read as TOML", err)
            self.assertNotIn("Traceback", err)

    def test_proof_status_refuses_a_package_or_proof_that_is_not_a_table(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for text, word in (("package = 5\n", "`package` of"),
                               ("[package]\nname = 5\n", "`package.name` of"),
                               ("proof = 5\n[package]\nproved = true\n", "`proof` of")):
                with self.subTest(text=text), _cwd(root):
                    (root / "rattle.toml").write_text(text, encoding="utf-8")
                    code, out, err = run_cargo_rattle("proof-status")
                    self.assertEqual(code, 1)
                    self.assertIn(word, err)
                    self.assertNotIn("Traceback", err)

    def test_proof_status_absent_or_false(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for setting in ("", "proved = false"):
                with self.subTest(setting=setting), _cwd(root):
                    (root / "rattle.toml").write_text(
                        f"[package]\n{setting}\n", encoding="utf-8")
                    code, out, err = run_cargo_rattle("proof-status", "--json")
                    self.assertEqual(code, 0, err)
                    self.assertIs(json.loads(out)[0]["proved"], False)

    def test_proof_status_json_output(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "rattle.toml").write_text(
                '[package]\nname = "demo"\nversion = "0.1.0"\nproved = true\n'
                '\n[proof]\nchecked = "2026-12-19"\n', encoding="utf-8")
            with _cwd(root):
                code, out, _ = run_cargo_rattle("proof-status", "--json")
            self.assertEqual(code, 0, out)
            rows = json.loads(out)
            self.assertEqual(rows[0]["package"], "demo")
            self.assertTrue(rows[0]["proved"])

    def test_proof_status_json_output_takes_a_toml_date(self):
        # TOML has dates and times, and a receipt may hold them, even in a list:
        # `checked = 2026-12-19`. The table prints them; JSON has to show them too.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "rattle.toml").write_text(
                '[package]\nname = "demo"\nproved = true\n'
                '\n[proof]\nchecked = 2026-12-19\ntimes = [10:30:00]\n', encoding="utf-8")
            with _cwd(root):
                code, out, err = run_cargo_rattle("proof-status", "--json")
            self.assertEqual(code, 0, err)
            proof = json.loads(out)[0]["proof"]
            self.assertEqual(proof["checked"], "2026-12-19")
            self.assertEqual(proof["times"], ["10:30:00"])

    def test_proof_status_prints_on_a_cp1252_pipe(self):
        # A Windows pipe encodes in cp1252, which has no check mark: the table
        # must fall back to plain words, not raise UnicodeEncodeError.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "rattle.toml").write_text(
                '[package]\nname = "demo"\nproved = true\n', encoding="utf-8")
            raw = io.BytesIO()
            pipe = io.TextIOWrapper(raw, encoding="cp1252", write_through=True)
            old_argv = cargo_rattle.sys.argv
            cargo_rattle.sys.argv = ["cargo-rattle", "proof-status"]
            try:
                with _cwd(root), contextlib.redirect_stdout(pipe):
                    cargo_rattle.main()
            finally:
                cargo_rattle.sys.argv = old_argv
            self.assertEqual(raw.getvalue().decode("cp1252").split(), ["demo", "proved"])


if __name__ == "__main__":
    unittest.main()