# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""The whole way of a package through an index, in one test: `new --lib`, `publish` against a copy of the
index, the validator's checks of that change (what the index's bot runs on a pull request), `search`,
`add NAME` in a program, and a build of the program with the package.

The index is a folder that the test makes, with the `config.json`, `hosts.txt` and `reserved.txt` of
tests/fixtures/index. The archive is never uploaded: the record names an https:// URL, as the index asks,
and the build takes the archive from `--archives` with `--offline`. No test opens a connection, and none
names the real index.

The first class uses the stand-in for the compiler, so it runs on any system. The second builds and runs
the program with the real compiler, and runs only when $RATTLE_COMPILER names a compiler package
(tests/real_compiler.py makes one).

Run: python3 -m unittest discover -s tests -v
"""

import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest
import urllib.request
from pathlib import Path
from unittest import mock

from test_build import Fake, make_compiler, write
from test_cargo_rattle import SCRIPT, _cwd, cargo_rattle, run_cargo_rattle
from test_metadata import no_network

HERE = Path(__file__).resolve().parent
VALIDATOR = HERE.parents[2] / ".github/scripts/crate_index.py"
OWNER, LOGIN = "1000001", "someone"  # invented, as in the RFC's example
URL = "https://github.com/someone/greet/releases/download/v0.1.0/greet-0.1.0.zip"
MAIN = 'fn main() {\n    println!("Twice 21 is {}.", greet::double(21));\n}\n'
POSIX = os.name != "nt"
REAL = os.environ.get("RATTLE_COMPILER")


class Way:
    """The steps, for a `cargo(folder, *argv)` that returns (code, stdout, stderr)."""

    def start(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cargo-rattle-index-")
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name).resolve()
        self.index = self.tmp / "index"
        self.index.mkdir()
        for name in ("config.json", "hosts.txt", "reserved.txt"):
            shutil.copy(HERE / "fixtures/index" / name, self.index / name)
        self.shelf = self.tmp / "shelf"
        self.shelf.mkdir()

    def ok(self, folder, *argv):
        code, out, err = self.cargo(folder, *argv)
        self.assertEqual(code, 0, out + err)
        return out, err

    def publish(self):
        """Make the package, and put what `publish` prints into the index, as a merged pull request would.
        Returns the lines."""
        self.ok(self.tmp, "new", "--lib", "greet")
        out, _ = self.ok(self.tmp, "publish", "greet", "--index", str(self.index), "--url", URL,
                         "--license", "Apache-2.0", "--description", "Doubles a small number",
                         "--owner", "%s=%s" % (OWNER, LOGIN))
        self.assertIn("The index file is packages/gr/greet.json (a new file)", out)
        self.assertIn("Nothing was sent.", out)
        lines = [line for line in out.splitlines() if line.startswith('{"t":')]
        self.assertEqual([json.loads(line)["t"] for line in lines], ["owners", "version"])
        shutil.copytree(self.index, self.tmp / "before")
        write(self.index / "packages/gr/greet.json", "".join(line + "\n" for line in lines))
        shutil.copy(self.tmp / "greet-0.1.0.zip", self.shelf / "greet-0.1.0.zip")
        return lines

    def program(self):
        """A program that finds the package, adds it by name and calls it. Returns its folder."""
        out, _ = self.ok(self.tmp, "search", "doubles", "--index", str(self.index))
        self.assertEqual(out, 'greet = "0.1.0"    # Doubles a small number\n')
        self.ok(self.tmp, "new", "app")
        app = self.tmp / "app"
        out, _ = self.ok(app, "add", "greet", "--index", str(self.index))
        self.assertIn("added greet 0.1.0, from the index", out)
        manifest = json.loads((app / "Rattle.json").read_text(encoding="utf-8"))
        record = json.loads((self.index / "packages/gr/greet.json").read_text(encoding="utf-8").splitlines()[1])
        self.assertEqual(manifest["packages"], {"greet": {
            "version": "0.1.0", "url": URL, "sha256": record["sha256"]}})
        self.assertEqual(record["sha256"], cargo_rattle.sha256_file(self.shelf / "greet-0.1.0.zip"))
        manifest["crates"]["app"]["deps"] = ["std", "greet"]
        write(app / "Rattle.json", json.dumps(manifest, indent=2) + "\n")
        write(app / "src/main.rt", MAIN)
        return app


class RoundTrip(Way, unittest.TestCase):
    """With the stand-in compiler, and with every way to open a connection closed."""

    def setUp(self):
        self.start()
        self.compiler = make_compiler(self.tmp / "compiler")
        self.fake = Fake()
        closed = [mock.patch.object(cargo_rattle, "run_compiler", self.fake),
                  mock.patch.object(urllib.request, "urlopen", no_network),
                  mock.patch.object(urllib.request, "urlretrieve", no_network),
                  mock.patch.object(socket, "create_connection", no_network),
                  mock.patch.object(Path, "home", return_value=self.tmp / "home"),
                  mock.patch.dict(os.environ, {"PATH": str(self.tmp / "empty")})]
        for patch in closed:
            patch.start()
            self.addCleanup(patch.stop)
        for name in ("RATTLE_COMPILER", "RATTLE_STD"):
            os.environ.pop(name, None)

    def cargo(self, folder, *argv):
        with _cwd(folder):
            return run_cargo_rattle(*argv)

    def test_a_published_package_is_found_added_by_name_and_built_into_a_program(self):
        self.publish()
        app = self.program()
        _, err = self.ok(app, "build", "--compiler", str(self.compiler), "--offline",
                         "--archives", str(self.shelf))
        self.assertLess(err.index("Compiling greet v0.1.0"), err.index("Compiling app v0.1.0"))
        command, = self.fake.commands("build")
        self.assertEqual([a for a in command if a.startswith(("greet=", "app="))],
                         ["greet=target/packages/greet-0.1.0/src/lib.rt,core,alloc,std",
                          "app=src/main.rt,core,std,greet"])

    def test_without_the_archive_the_build_stops_and_names_the_url(self):
        self.publish()
        app = self.program()
        code, _, err = self.cargo(app, "build", "--compiler", str(self.compiler), "--offline")
        self.assertEqual(code, 1)
        self.assertIn(URL, err)
        self.assertEqual(self.fake.calls, [])

    @unittest.skipUnless(VALIDATOR.is_file(), "needs .github/scripts/crate_index.py of the repository")
    def test_the_validator_passes_the_change_that_publish_printed(self):
        lines = self.publish()

        def validator(*argv):
            return subprocess.run([sys.executable, "-B", str(VALIDATOR), *argv], capture_output=True, text=True,
                                  encoding="utf-8")
        change = validator("check", str(self.tmp / "before"), str(self.index), "--author", OWNER,
                           "--author-login", LOGIN, "--recent-new-names", "0")
        self.assertEqual(change.returncode, 0, change.stdout + change.stderr)
        whole = validator("lint", str(self.index))
        self.assertEqual((whole.returncode, whole.stdout), (0, "ok: 1 packages, 1 versions\n"), whole.stderr)
        record = write(self.tmp / "record.json", lines[1] + "\n")
        archive = validator("archive", "greet", str(record), "--file", str(self.shelf / "greet-0.1.0.zip"))
        self.assertEqual(archive.returncode, 0, archive.stdout + archive.stderr)
        # Another author than the first owner is refused.
        other = validator("check", str(self.tmp / "before"), str(self.index), "--author", "1000002",
                          "--author-login", "other", "--recent-new-names", "0")
        self.assertEqual(other.returncode, 1, other.stdout + other.stderr)
        self.assertIn("owner-author", other.stdout)
        # So is a fourth new name of one account in a day.
        many = validator("check", str(self.tmp / "before"), str(self.index), "--author", OWNER,
                         "--author-login", LOGIN, "--recent-new-names", "3")
        self.assertEqual(many.returncode, 1, many.stdout + many.stderr)
        self.assertIn("name-rate", many.stdout + many.stderr)


@unittest.skipUnless(REAL and POSIX, "needs $RATTLE_COMPILER, a compiler package for Linux")
class RealCompiler(Way, unittest.TestCase):
    """The same way, and the program runs."""

    def setUp(self):
        self.start()

    def cargo(self, folder, *argv):
        done = subprocess.run([sys.executable, str(SCRIPT), *argv], cwd=folder, capture_output=True, text=True,
                              encoding="utf-8")
        return done.returncode, done.stdout, done.stderr

    def test_the_program_runs_with_the_package_it_added_by_name(self):
        self.publish()
        app = self.program()
        out, err = self.ok(app, "run", "--offline", "--archives", str(self.shelf))
        self.assertEqual(out, "Twice 21 is 42.\n")
        self.assertEqual(err.count("nothing was proved"), 1)


if __name__ == "__main__":
    unittest.main()
