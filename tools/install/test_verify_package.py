#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Offline tests of the exact command release.yml runs before signing."""
import gzip
import hashlib
import io
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

VERIFY = Path(__file__).with_name("verify_package.py").resolve()
ROOT = "rattle-x86_64-linux"
TAG = "v1.0.0-test"
COMMIT = "a" * 40
COMPILER = hashlib.sha256(b"compiler").hexdigest()
VERSION = f"{TAG}\ncommit {COMMIT}\nrattle sha256 {COMPILER}\nplatform x86_64-linux\n".encode()


class VerifyPackageTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cargo = Path(tmp.name) / "cargo-rattle"
        self.cargo.write_bytes(b"tagged script")
        self.archive = Path(tmp.name) / f"{ROOT}.tar.gz"
        self.files = {"VERSION": VERSION, "rattle": b"compiler", "cargo-rattle": self.cargo.read_bytes(),
                      "LICENSE": b"terms", "NOTICE": b"notice", "licenses/rattle/LICENSE": b"terms"}
        for crate in ("core", "os", "access", "heap", "global", "alloc", "std"):
            for extension in ("rti", "rtc", "rtg", "rtb", "rts", "rto"):
                self.files[f"std/{crate}.{extension}"] = b"library"

    def check(self, error=None, *, extra=None, tested=None, disabled=None, split=False):
        with tarfile.open(self.archive, "w:gz") as tar:
            for name in (ROOT, ROOT + "/std", ROOT + "/licenses", ROOT + "/licenses/rattle"):
                entry = tarfile.TarInfo(name)
                entry.type = tarfile.DIRTYPE
                entry.mode = 0o755
                tar.addfile(entry)
            for name, body in self.files.items():
                entry = tarfile.TarInfo(f"{ROOT}/{name}")
                entry.mode = 0o755 if name in ("rattle", "cargo-rattle") and name != disabled else 0o644
                entry.size = len(body)
                tar.addfile(entry, io.BytesIO(body))
            if extra is not None:
                tar.addfile(extra)
        if split:
            # Split the tar just before its last header. A reader that stops
            # after the first gzip member misses a duplicate compiler.
            data = gzip.decompress(self.archive.read_bytes())
            with tarfile.open(fileobj=io.BytesIO(data)) as tar:
                offset = tar.getmembers()[-1].offset
            self.archive.write_bytes(gzip.compress(data[:offset]) + gzip.compress(data[offset:]))
        # Unless the trial mismatch itself is under test, even a changed
        # archive has a matching sum. The tool checks must stand on their own.
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        result = subprocess.run([sys.executable, "-I", "-B", str(VERIFY), str(self.archive), COMPILER,
                                 str(self.cargo), digest if tested is None else tested, TAG, COMMIT],
                                cwd=self.archive.parent, capture_output=True, text=True)
        if error is None:
            self.assertEqual(result.returncode, 0, result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)
        self.assertFalse((self.archive.parent / ROOT).exists())
        return digest

    def test_only_the_archive_that_passed_the_trial_can_be_signed(self):
        tested = self.check()
        self.files["std/std.rti"] = b"changed interface"
        self.check("does not match the tested package", tested=tested)

    def test_changed_tools_with_the_right_version_and_a_new_sum(self):
        for name, message in (("rattle", "compiler differs"), ("cargo-rattle", "cargo-rattle differs")):
            with self.subTest(name=name):
                original = self.files[name]
                self.files[name] = b"changed"
                self.check(message)
                self.files[name] = original

    def test_version_must_match_the_inputs_byte_for_byte(self):
        for body in (VERSION.replace(COMPILER.encode(), b"0" * 64), VERSION + b"\n"):
            with self.subTest(body=body):
                self.files["VERSION"] = body
                self.check("VERSION differs")

    def test_the_required_library_and_license_files_must_be_present(self):
        for name in ("std/alloc.rts", "LICENSE", "NOTICE", "licenses/rattle/LICENSE"):
            with self.subTest(name=name):
                body = self.files.pop(name)
                self.check("missing file")
                self.files[name] = body
        self.files["std/core.baseline.rto"] = b"stray object"
        self.check("unexpected file")

    def test_each_tool_must_be_present_and_executable(self):
        for name in ("rattle", "cargo-rattle"):
            with self.subTest(name=name):
                self.check("unexpected file type or mode", disabled=name)
                body = self.files.pop(name)
                self.check(f"missing file {name}")
                self.files[name] = body

    def test_a_second_gzip_member_cannot_replace_the_compiler(self):
        self.check("duplicate path", extra=tarfile.TarInfo(f"{ROOT}/rattle"), split=True)

    def test_duplicate_and_aliased_names_are_refused(self):
        self.check("duplicate path", extra=tarfile.TarInfo(f"{ROOT}/rattle"))
        for path in ("other", f"/{ROOT}/rattle", f"{ROOT}/./rattle", f"{ROOT}//rattle", f"{ROOT}/std/../rattle"):
            with self.subTest(path=path):
                self.check("unsafe path", extra=tarfile.TarInfo(path))

    def test_links_and_special_files_are_refused(self):
        for kind in (tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.FIFOTYPE):
            with self.subTest(kind=kind):
                entry = tarfile.TarInfo(f"{ROOT}/std/extra")
                entry.type = kind
                entry.linkname = f"{ROOT}/rattle"
                self.check("unexpected file type or mode", extra=entry)


if __name__ == "__main__":
    unittest.main()
