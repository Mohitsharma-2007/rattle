#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Tests of install.sh (#1371), with a stand-in release on disk.

Each test makes a release folder (a package, SHA256SUMS and its signature,
signed with a key made for the test), a copy of install.sh whose RELEASE_KEY
is that key, and runs it with --base-url file://... The planted faults (a
changed package, a changed SHA256SUMS, a signature by another key, a missing
signature or line, an entry outside the package, an unknown platform) must
each stop the script before it installs anything. So must a script whose
download was cut short, and a swap that fails, or that a signal stops, must
leave the old package.

The copy takes the test's key in place of whatever the RELEASE_KEY line of
install.sh holds, so these tests pass unchanged while that line is empty and
once the owner has written the real key there. Because no copy keeps that
line, ReleaseKeyLineTest reads it as it is in the tree.

    python3 -B tools/install/test_install.py

Needs sh, curl, tar, gzip, find, readlink and ssh-keygen, as install.sh does. Runs on Linux
and macOS; the platform is faked with a `uname` put first on PATH. Every
test fakes `uname`, and a few put one more stand-in beside it and say so:
`mv`, `rm`, `ln`, `cp`, `tar`, `curl` or `ssh-keygen`. Nothing else is faked: on
Linux the script still reads the real /proc/cpuinfo, so the machine must be
x86-64 with AVX2.
"""
import hashlib
import io
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "install.sh"
NAMESPACE = "openrattle-release"
PACKAGE = "rattle-x86_64-linux"
ARCHIVE = PACKAGE + ".tar.gz"
# The one line of install.sh that holds the release key, whatever it holds.
KEY_LINE = re.compile(r"^RELEASE_KEY=.*$", re.MULTILINE)

FAKE_RATTLE = "#!/bin/sh\necho 'fake rattle' \"$@\"\n"
# VERSION as package.sh writes it: the release, the commit, the compiler's sum, the platform.
VERSION = "v0.0.0-test\ncommit %s\nrattle sha256 %s\nplatform x86_64-linux\n" % ("0" * 40, "0" * 64)
FAKE_UNAME = """#!/bin/sh
case "$1" in
  -s) echo "$FAKE_OS" ;;
  -m) echo "$FAKE_ARCH" ;;
  *) echo "$FAKE_OS" ;;
esac
"""


def run_tool(command):
    """Runs a command the tests themselves need and returns what it printed. If it fails, the error holds its words."""
    done = subprocess.run(command, capture_output=True, text=True, stdin=subprocess.DEVNULL)
    if done.returncode != 0:
        raise AssertionError("%s exited %d: %s" % (" ".join(command), done.returncode,
                                                   (done.stderr or done.stdout).strip()))
    return done.stdout


def make_key(folder, name):
    folder = folder / "keys"
    folder.mkdir(exist_ok=True)
    key = folder / name
    run_tool(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", name, "-f", str(key)])
    return key, (folder / (name + ".pub")).read_text().strip()


def with_release_key(key, text=None):
    """install.sh's text with KEY on its RELEASE_KEY line, in place of whatever the line holds."""
    if text is None:
        text = SCRIPT.read_text()
    changed, count = KEY_LINE.subn(lambda _: "RELEASE_KEY='%s'" % key, text)
    if count != 1:
        raise AssertionError("install.sh must have exactly one RELEASE_KEY= line, not %d" % count)
    return changed


def release_key_problem(text):
    """What is wrong with the RELEASE_KEY line of an install.sh, or None.

    release.yml reads the key from between the single quotes and compares its
    first two words, and install.yml, release.yml's trial of the package and
    these tests replace the whole line, so there is one line of that shape. It is empty until the owner makes the key,
    and afterwards one public key as release.pub has it: TYPE BASE64 COMMENT.
    """
    lines = [line for line in text.splitlines() if line.startswith("RELEASE_KEY=")]
    if len(lines) != 1:
        return "install.sh must have exactly one RELEASE_KEY= line, not %d" % len(lines)
    shape = re.fullmatch(r"RELEASE_KEY='([^']*)'", lines[0])
    if shape is None:
        return "the line must be RELEASE_KEY='...', the key between single quotes: " + lines[0]
    key = shape.group(1)
    if not key:
        return None
    if not re.fullmatch(r"[^ ]+ [^ ]+( .*)?", key):
        return "the key must be TYPE BASE64 COMMENT with one space between them, as release.pub has it: " + lines[0]
    with tempfile.TemporaryDirectory() as tmp:
        public = Path(tmp) / "release.pub"
        public.write_text(key + "\n")
        done = subprocess.run(["ssh-keygen", "-l", "-f", str(public)], capture_output=True, text=True,
                              stdin=subprocess.DEVNULL)
    if done.returncode != 0:
        return "ssh-keygen does not read RELEASE_KEY as a public key: " + (done.stderr or done.stdout).strip()
    return None


def sign(key, path, namespace=NAMESPACE):
    """Writes PATH.sig, as release.yml does."""
    sig = Path(str(path) + ".sig")
    if sig.exists():
        sig.unlink()
    run_tool(["ssh-keygen", "-q", "-Y", "sign", "-f", str(key), "-n", namespace, str(path)])


def tar_gz(entries):
    """A .tar.gz of [(name, bytes, or None for a folder, or a link's target, mode, kind)]."""
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w:gz") as tar:
        for name, body, mode, kind in entries:
            info = tarfile.TarInfo(name)
            info.mode = mode
            if kind == "dir":
                info.type = tarfile.DIRTYPE
                tar.addfile(info)
            elif kind in ("symlink", "hardlink"):
                info.type = tarfile.SYMTYPE if kind == "symlink" else tarfile.LNKTYPE
                info.linkname = body
                tar.addfile(info)
            elif kind == "fifo":
                info.type = tarfile.FIFOTYPE
                tar.addfile(info)
            else:
                info.size = len(body)
                tar.addfile(info, io.BytesIO(body))
    return data.getvalue()


def good_entries(rattle=FAKE_RATTLE):
    return [
        (PACKAGE, None, 0o755, "dir"),
        (PACKAGE + "/rattle", rattle.encode(), 0o755, "file"),
        (PACKAGE + "/cargo-rattle", b"#!/bin/sh\necho 'fake cargo-rattle'\n", 0o755, "file"),
        (PACKAGE + "/std", None, 0o755, "dir"),
        (PACKAGE + "/std/std.rti", b"interface", 0o644, "file"),
        (PACKAGE + "/VERSION", VERSION.encode(), 0o644, "file"),
    ]


class InstallTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="rattle-install-test."))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.key, self.public = make_key(self.tmp, "release")
        self.release = self.tmp / "release"
        self.release.mkdir()
        self.home = self.tmp / "home" / ".rattle"
        self.bin = self.tmp / "home" / ".local" / "bin"
        # The script under test, with the test's key in place of the release key.
        self.script = self.tmp / "install.sh"
        self.script.write_text(with_release_key(self.public))
        fake = self.tmp / "fake-bin"
        fake.mkdir()
        (fake / "uname").write_text(FAKE_UNAME)
        (fake / "uname").chmod(0o755)
        self.fake_bin = fake
        self.publish(tar_gz(good_entries()))

    def publish(self, archive, sums=None, signer=None):
        """Writes a release: the package, SHA256SUMS (its sum, unless `sums` is given) and a signature."""
        (self.release / ARCHIVE).write_bytes(archive)
        if sums is None:
            sums = "%s  %s\n" % (hashlib.sha256(archive).hexdigest(), ARCHIVE)
        (self.release / "SHA256SUMS").write_text(sums)
        sign(signer or self.key, self.release / "SHA256SUMS")

    def environment(self, os_name="Linux", arch="x86_64"):
        """What the script runs in: the faked platform, a home of its own, and none of its own variables."""
        env = dict(os.environ)
        env.update({"FAKE_OS": os_name, "FAKE_ARCH": arch, "HOME": str(self.tmp / "home"),
                    "PATH": "%s%s%s" % (self.fake_bin, os.pathsep, os.environ["PATH"])})
        for name in ("RATTLE_VERSION", "RATTLE_HOME", "RATTLE_BIN_DIR", "RATTLE_BASE_URL"):
            env.pop(name, None)
        return env

    def run_script(self, os_name="Linux", arch="x86_64", script=None, extra=(), piped=False, options=None, env=None):
        """Runs the script as a file, or PIPED into sh as the one command of README.md runs it."""
        env = dict(self.environment(os_name, arch), **(env or {}))
        script = script or self.script
        if options is None:
            options = ["--base-url", self.release.as_uri()] + list(extra)
        if piped:
            return subprocess.run(["sh", "-s", "--"] + options, env=env, capture_output=True, text=True,
                                  input=script.read_text())
        return subprocess.run(["sh", str(script)] + options, env=env, capture_output=True, text=True,
                              stdin=subprocess.DEVNULL)

    def assert_installed(self, done):
        self.assertEqual(done.returncode, 0, done.stderr)
        rattle = self.bin / "rattle"
        self.assertTrue(rattle.is_symlink(), done.stderr)
        self.assertEqual(run_tool([str(rattle), "hello"]), "fake rattle hello\n")
        self.assertTrue((self.home / PACKAGE / "std" / "std.rti").is_file())
        self.assertTrue((self.bin / "cargo-rattle").is_symlink())

    def assert_refused(self, done, words):
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertIn(words, done.stderr)
        self.assertFalse(os.path.lexists(self.bin / "rattle"), "installed despite: " + done.stderr)
        self.assertFalse(os.path.lexists(self.bin / "cargo-rattle"), "installed despite: " + done.stderr)
        self.assertFalse((self.home / PACKAGE).exists(), "unpacked despite: " + done.stderr)

    # ---- what works -------------------------------------------------------

    def test_a_good_release_installs_and_rattle_runs_from_the_bin_folder(self):
        done = self.run_script()
        self.assert_installed(done)
        self.assertIn("is signed by the release key", done.stderr)
        self.assertIn("matches SHA256SUMS", done.stderr)
        self.assertIn("rattle install: installed v0.0.0-test in %s" % (self.home / PACKAGE), done.stderr.splitlines())

    def test_the_profile_line_treats_the_bin_folder_as_text(self):
        done = self.run_script()
        self.assert_installed(done)
        self.assertIn('    export PATH="%s:$PATH"' % self.bin, done.stderr.splitlines())
        folder = self.tmp / """it's "my" $HOME `here` \\ !"""
        done = self.run_script(extra=["--bin-dir", str(folder)])
        self.assertEqual(done.returncode, 0, done.stderr)
        quoted = str(folder).replace("'", """'"'"'""")
        self.assertIn("    export PATH='%s':\"$PATH\"" % quoted, done.stderr.splitlines())

    def test_the_profile_line_is_omitted_for_a_colon_or_control_character(self):
        for name in ("a:b", "a\nb", "a\tb"):
            with self.subTest(name=name):
                done = self.run_script(extra=["--bin-dir", str(self.tmp / name)])
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertNotIn("export PATH=", done.stderr)
                self.assertNotIn(name, done.stderr)

    def test_a_second_install_replaces_the_first(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        done = self.run_script()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(run_tool([str(self.bin / "rattle")]), "new rattle\n")
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), [PACKAGE])

    def test_a_sum_marked_binary_is_read(self):
        archive = (self.release / ARCHIVE).read_bytes()
        self.publish(archive, sums="%s *%s\n" % (hashlib.sha256(archive).hexdigest(), ARCHIVE))
        self.assert_installed(self.run_script())

    def test_extra_fields_on_the_packages_checksum_line_are_refused(self):
        archive = (self.release / ARCHIVE).read_bytes()
        digest = hashlib.sha256(archive).hexdigest()
        for separator in ("  ", " *"):
            with self.subTest(separator=separator):
                self.publish(archive, sums=f"{digest}{separator}{ARCHIVE} extra\n")
                done = self.run_script()
                self.assert_refused(done, "malformed")
                self.assertNotIn("downloading " + ARCHIVE, done.stderr)

    def test_other_lines_of_sha256sums_are_passed_over(self):
        archive = (self.release / ARCHIVE).read_bytes()
        sums = "%s  rattle-arm64-macos.tar.gz\n%s  %s\n" % ("0" * 64, hashlib.sha256(archive).hexdigest(), ARCHIVE)
        self.publish(archive, sums=sums)
        self.assert_installed(self.run_script())

    def test_the_tests_key_replaces_a_key_already_written_in_the_script(self):
        # As on the day the owner writes the real key: the line holds a key that did not sign this release.
        _, written = make_key(self.tmp, "written")
        with_a_key = with_release_key(written)
        self.assertIn("RELEASE_KEY='%s'\n" % written, with_a_key)
        self.script.write_text(with_release_key(self.public, with_a_key))
        self.assertNotIn(written, self.script.read_text())
        self.assert_installed(self.run_script())

    def test_the_script_piped_into_sh_installs(self):
        done = self.run_script(piped=True)
        self.assert_installed(done)
        self.assertIn("rattle install: installed v0.0.0-test in %s" % (self.home / PACKAGE), done.stderr.splitlines())

    def test_with_no_address_given_the_files_come_from_the_release_on_github(self):
        # No test reaches GitHub. A stand-in `curl` serves the release's files at GitHub's addresses,
        # refuses every other address, and writes down how it was called.
        calls = self.tmp / "curl-calls"
        fake = self.fake_bin / "curl"
        fake.write_text('#!/bin/sh\nprintf \'%%s\\n\' "$*" >> "%s"\n'
                        'while [ $# -gt 1 ]; do [ "$1" != -o ] || out=$2; shift; done\n'
                        'case $1 in\n'
                        '  "$SERVED_AT"/*) exec cp "%s/${1##*/}" "$out" ;;\n'
                        'esac\n'
                        'echo "curl: (22) nothing at $1" >&2\nexit 22\n' % (calls, self.release))
        fake.chmod(0o755)
        site = "https://github.com/openrattleorg/rattle/releases"
        for options, served_at in (([], site + "/latest/download"),
                                   (["--version", "v0.0.0-test"], site + "/download/v0.0.0-test")):
            with self.subTest(options=options):
                calls.write_text("")
                self.assert_installed(self.run_script(options=options, env={"SERVED_AT": served_at}))
                lines = calls.read_text().splitlines()
                self.assertEqual([line.rsplit(" ", 1)[1] for line in lines],
                                 ["%s/%s" % (served_at, name) for name in ("SHA256SUMS", "SHA256SUMS.sig", ARCHIVE)])
                for line in lines:
                    self.assertTrue(line.startswith("--proto =https --tlsv1.2 "), line)

    def test_an_address_is_taken_as_it_is_written(self):
        # curl reads [ ] and { } in an address as ranges and lists unless it is told not to.
        odd = self.tmp / "mirror[1]{a,b}"
        shutil.copytree(self.release, odd)
        self.assert_installed(self.run_script(options=["--base-url", "file://" + str(odd)]))

    def test_a_link_to_a_folder_in_the_bin_folder_is_replaced(self):
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        self.bin.mkdir(parents=True)
        (self.bin / "rattle").symlink_to(elsewhere)
        self.assert_installed(self.run_script())
        self.assertEqual(os.readlink(self.bin / "rattle"), str(self.home / PACKAGE / "rattle"))
        self.assertEqual(list(elsewhere.iterdir()), [])

    def test_what_a_stopped_run_left_behind_is_removed(self):
        # Each name has the number of the process that made it. No process has these: they are
        # above the largest number that Linux or macOS gives one.
        self.assert_installed(self.run_script())
        for name in (".%s.new.4194998.aB3xyz" % PACKAGE, ".%s.old.4194999.aB3xyz" % PACKAGE):
            shutil.copytree(self.home / PACKAGE, self.home / name)
        self.assert_installed(self.run_script())
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), [PACKAGE])

    def test_what_a_stopped_run_left_behind_is_removed_before_the_next_copy(self):
        # The copy may need the space. The stand-in for cp writes down what is there when it starts.
        self.assert_installed(self.run_script())
        for kind in ("new", "old"):
            shutil.copytree(self.home / PACKAGE, self.home / (".%s.%s.4194998.aB3xyz" % (PACKAGE, kind)))
        seen = self.tmp / "seen"
        fake_cp = self.fake_bin / "cp"
        fake_cp.write_text('#!/bin/sh\nls -A "%s" >> "%s"\nexec "%s" "$@"\n' % (self.home, seen, shutil.which("cp")))
        fake_cp.chmod(0o755)
        self.assert_installed(self.run_script())
        self.assertIn(PACKAGE, seen.read_text().splitlines())
        self.assertNotIn("4194998", seen.read_text())

    def test_a_folder_with_the_same_number_is_removed_only_when_it_is_a_day_old(self):
        # In a container the script can have the same process number each time. A run in another
        # container can have it at this moment too, and a home that both use.
        self.assert_installed(self.run_script())
        for kind, day_old in (("new", True), ("old", True), ("new", False), ("old", False)):
            with self.subTest(kind=kind, day_old=day_old):
                prefix = self.home / (".%s.%s." % (PACKAGE, kind))
                done = subprocess.run(["sh", "-c", 'cp -R "$1" "$2$$" || exit 1; %s shift 2; exec sh "$@"'
                                       % ('touch -t 202601010000 "$2$$" || exit 1;' if day_old else ""), "prepare",
                                       str(self.home / PACKAGE), str(prefix), str(self.script), "--base-url", self.release.as_uri()],
                                      env=self.environment(), capture_output=True, text=True)
                self.assert_installed(done)
                left = [p for p in self.home.iterdir() if p.name != PACKAGE]
                self.assertEqual(len(left), 0 if day_old else 1)
                for folder in left:
                    self.assertTrue((folder / "rattle").is_file())
                    shutil.rmtree(folder)

    def test_what_a_run_that_is_still_going_holds_is_left_alone(self):
        # This test's own process stands for the other run: it is alive for as long as the script runs.
        self.assert_installed(self.run_script())
        theirs = [".%s.%s.%d.aB3xyz" % (PACKAGE, kind, os.getpid()) for kind in ("new", "old")]
        for name in theirs:
            shutil.copytree(self.home / PACKAGE, self.home / name)
        self.assert_installed(self.run_script())
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), sorted(theirs + [PACKAGE]))

    def test_two_runs_in_one_home_leave_each_others_staged_files_alone(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        # The first run stops at the end of its `cp`, its package staged whole, until the second run
        # has come and gone: the stand-in copies, then waits for a file that the test makes.
        copied, go = self.tmp / "copied", self.tmp / "go"
        fake_cp = self.fake_bin / "cp"
        fake_cp.write_text('#!/bin/sh\n"%s" "$@" || exit\n[ ! -e "%s" ] || exit 0\n: > "%s"\n'
                           'tries=0\nwhile [ ! -e "%s" ] && [ "$tries" -lt 60 ]; do sleep 1; tries=$((tries + 1)); done\n'
                           % (shutil.which("cp"), copied, copied, go))
        fake_cp.chmod(0o755)
        first = subprocess.Popen(["sh", str(self.script), "--base-url", self.release.as_uri()], env=self.environment(),
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        try:
            for _ in range(300):
                if copied.exists() or first.poll() is not None:
                    break
                time.sleep(0.1)
            self.assertTrue(copied.exists() and first.poll() is None, "the first run did not get as far as its copy")
            second = self.run_script()
            self.assertEqual(second.returncode, 0, second.stderr)
            go.write_text("")
            _, errors = first.communicate(timeout=120)
        finally:
            go.write_text("")
            if first.poll() is None:
                first.kill()
                first.communicate()
        self.assertEqual(first.returncode, 0, errors)
        self.assertEqual(run_tool([str(self.bin / "rattle")]), "new rattle\n")
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), [PACKAGE])

    @unittest.skipIf(os.geteuid() == 0, "root can remove anything")
    def test_a_leftover_that_cannot_be_removed_stops_nothing(self):
        self.assert_installed(self.run_script())
        left = self.home / (".%s.old.4194997.aB3xyz" % PACKAGE)
        shutil.copytree(self.home / PACKAGE, left)
        (left / "std").chmod(0o555)
        self.addCleanup((left / "std").chmod, 0o755)
        done = self.run_script()
        self.assert_installed(done)
        self.assertIn("could not remove %s" % left, done.stderr)
        self.assertIn("rattle install: installed v0.0.0-test in %s" % (self.home / PACKAGE), done.stderr.splitlines())
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), sorted([left.name, PACKAGE]))

    @unittest.skipIf(os.geteuid() == 0, "root can remove anything")
    def test_an_old_package_that_cannot_be_removed_does_not_undo_the_new_one(self):
        self.assert_installed(self.run_script())
        locked = self.home / PACKAGE / "std"
        locked.chmod(0o555)
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        done = self.run_script()
        aside = [p for p in self.home.iterdir() if p.name != PACKAGE]
        for folder in aside:
            self.addCleanup((folder / "std").chmod, 0o755)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("the old one could not be removed", done.stderr)
        self.assertIn("rattle install: installed v0.0.0-test in %s" % (self.home / PACKAGE), done.stderr.splitlines())
        self.assertEqual(run_tool([str(self.bin / "rattle")]), "new rattle\n")
        self.assertEqual(len(aside), 1, str(aside))

    def test_a_dangling_link_where_the_package_goes_is_replaced(self):
        self.home.mkdir(parents=True)
        (self.home / PACKAGE).symlink_to(self.tmp / "gone")
        self.assert_installed(self.run_script())
        self.assertFalse((self.home / PACKAGE).is_symlink())
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), [PACKAGE])

    def test_the_release_asked_for_is_installed(self):
        for piped in (False, True):
            with self.subTest(piped=piped):
                done = self.run_script(piped=piped, extra=["--version", "v0.0.0-test"])
                self.assert_installed(done)
                self.assertIn("rattle install: installed v0.0.0-test in %s" % (self.home / PACKAGE), done.stderr.splitlines())

    def test_help_lists_every_option_and_installs_nothing(self):
        options = re.findall(r"^ +(--[a-z-]+)\)", self.script.read_text(), re.MULTILINE)
        self.assertEqual(options, ["--version", "--home", "--bin-dir", "--base-url"])
        for piped in (False, True):
            with self.subTest(piped=piped):
                done = self.run_script(piped=piped, options=["--help"])
                self.assertEqual((done.returncode, done.stderr), (0, ""))
                lines = done.stdout.splitlines()
                self.assertEqual(lines[0], "Installs the Rattle compiler from a release of openrattleorg/rattle:")
                self.assertEqual(lines[-1], "what the checks do and do not show.")
                self.assertRegex(done.stdout, r"\bfind\b")
                self.assertRegex(done.stdout, r"\breadlink\b")
                self.assertEqual([line.split()[0] for line in lines if line.startswith("  --")], options)
                self.assertFalse((self.tmp / "home").exists())

    # ---- planted faults ---------------------------------------------------

    def test_a_package_changed_after_signing_is_refused(self):
        archive = (self.release / ARCHIVE).read_bytes()
        changed = tar_gz(good_entries(rattle="#!/bin/sh\necho 'planted'\n"))
        self.assertNotEqual(archive, changed)
        (self.release / ARCHIVE).write_bytes(changed)
        self.assert_refused(self.run_script(), "but SHA256SUMS says")

    def test_a_changed_package_is_refused_when_the_script_is_piped_into_sh(self):
        (self.release / ARCHIVE).write_bytes(tar_gz(good_entries(rattle="#!/bin/sh\necho 'planted'\n")))
        self.assert_refused(self.run_script(piped=True), "but SHA256SUMS says")

    def test_a_sha256sums_changed_after_signing_is_refused(self):
        changed = tar_gz(good_entries(rattle="#!/bin/sh\necho 'planted'\n"))
        (self.release / ARCHIVE).write_bytes(changed)
        # The sum now matches the planted package, but the signature is of the old text.
        (self.release / "SHA256SUMS").write_text("%s  %s\n" % (hashlib.sha256(changed).hexdigest(), ARCHIVE))
        self.assert_refused(self.run_script(), "does not check against the release key")

    def test_a_signature_by_another_key_is_refused(self):
        other, _ = make_key(self.tmp, "other")
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'planted'\n")), signer=other)
        self.assert_refused(self.run_script(), "does not check against the release key")

    def test_a_signature_in_another_namespace_is_refused(self):
        sign(self.key, self.release / "SHA256SUMS", namespace="file")
        self.assert_refused(self.run_script(), "does not check against the release key")

    def assert_missing_tool(self, missing):
        # Put everything needed to download and unpack the package on PATH, except one tool.
        checksum = "sha256sum" if shutil.which("sha256sum") else "shasum"
        for tool in ("sh", "grep", "curl", "tar", "gzip", "find", "readlink", "ssh-keygen", checksum,
                     "mktemp", "rm", "awk", "cut", "mkdir"):
            if tool != missing:
                (self.fake_bin / tool).symlink_to(shutil.which(tool))
        done = self.run_script(env={"PATH": str(self.fake_bin)})
        self.assert_refused(done, missing + " is needed")
        self.assertNotIn("downloading", done.stderr)

    def test_a_missing_find_is_reported_before_any_download(self):
        self.assert_missing_tool("find")

    def test_a_missing_readlink_is_reported_before_any_download(self):
        self.assert_missing_tool("readlink")

    def test_an_ssh_keygen_too_old_to_check_a_signature_is_named(self):
        # OpenSSH before 8.1 has no -Y. The first two messages come from OpenSSH 7.6 on Ubuntu 18.04
        # and 7.9 on Alpine 3.9. Check the two other wordings the script recognizes as well.
        for words in ("unknown option -- Y", "ssh-keygen: unrecognized option: Y",
                      "ssh-keygen: illegal option -- Y", "ssh-keygen: invalid option -- Y"):
            with self.subTest(words=words):
                fake = self.fake_bin / "ssh-keygen"
                fake.write_text('#!/bin/sh\necho "%s" >&2\necho "usage: ssh-keygen [-q] ..." >&2\nexit 1\n' % words)
                fake.chmod(0o755)
                done = self.run_script()
                self.assert_refused(done, "OpenSSH 8.1 or later is needed")
                self.assertIn(words, done.stderr)
                self.assertNotIn("does not check against the release key", done.stderr)
                self.assertNotIn("downloading", done.stderr, "it was said only after the downloads")

    def test_a_refused_signature_is_not_taken_for_an_old_ssh_keygen(self):
        # What ssh-keygen says of a signature can hold words of the downloaded file. This stand-in answers
        # the first question as OpenSSH 8.1 and later do, then refuses the signature in the very words
        # that an old ssh-keygen uses.
        fake = self.fake_bin / "ssh-keygen"
        fake.write_text('#!/bin/sh\n'
                        '[ $# -gt 2 ] || { echo "Too few arguments for verify: missing namespace" >&2; exit 255; }\n'
                        'echo \'Signature verification failed: unsupported hash algorithm "unknown option"\' >&2\n'
                        'exit 255\n')
        fake.chmod(0o755)
        done = self.run_script()
        self.assert_refused(done, "does not check against the release key")
        self.assertIn("unsupported hash algorithm", done.stderr)
        self.assertNotIn("OpenSSH 8.1 or later is needed", done.stderr)

    def test_a_missing_signature_is_refused(self):
        Path(str(self.release / "SHA256SUMS") + ".sig").unlink()
        self.assert_refused(self.run_script(), "could not download")

    def test_a_release_that_is_not_there_is_refused(self):
        # As between the day the key is written and the first release: nothing to download.
        shutil.rmtree(self.release)
        done = self.run_script()
        self.assert_refused(done, "has not been published")
        self.assertNotIn("SHA256SUMS.sig", done.stderr, "it went on to the next file")

    def test_another_release_than_the_one_asked_for_is_refused(self):
        # As when an older release's files are served at a newer one's address: the signature and the sum check.
        done = self.run_script(extra=["--version", "v0.0.1"])
        self.assert_refused(done, "is v0.0.0-test, not the v0.0.1 that was asked for")
        self.assertIn("matches SHA256SUMS", done.stderr)

    def test_an_empty_release_name_is_refused(self):
        # As `--version "$PIN"` with PIN not set. It must not quietly mean the latest release.
        for options in (["--version", ""], ["--version"]):
            with self.subTest(options=options):
                done = self.run_script(extra=options)
                self.assert_refused(done, "--version needs a release")
                self.assertNotIn("downloading", done.stderr)

    def test_a_package_that_names_no_release_is_refused_when_one_is_asked_for(self):
        self.publish(tar_gz([e for e in good_entries() if not e[0].endswith("/VERSION")]))
        self.assert_refused(self.run_script(extra=["--version", "v0.0.0-test"]), "has no %s/VERSION" % PACKAGE)
        # With no release asked for, the same package installs.
        self.assert_installed(self.run_script())

    def test_a_script_whose_download_was_cut_short_does_nothing(self):
        # Piped into sh, a script that did not arrive whole must not run in part. Cut at the end of every
        # line, and at every byte of its last lines, with a release that the whole script installs.
        text = self.script.read_text()
        self.assertTrue(text.endswith("\n") and not text.endswith("\n\n"), text[-60:])
        whole = len(text) - 1
        cuts = sorted({found.end() for found in re.finditer("\n", text)} | set(range(whole - 80, whole)))
        # The release's address is in the environment, so that `main` with its options lost would install too.
        env = dict(self.environment(), RATTLE_BASE_URL=self.release.as_uri())
        for cut in cuts:
            if cut >= whole:
                continue
            done = subprocess.run(["sh", "-s"], input=text[:cut], env=env, capture_output=True, text=True)
            if os.path.lexists(self.bin / "rattle") or (self.home / PACKAGE).exists():
                self.fail("cut after %d of its %d bytes, the script installed: ...%r\n%s"
                          % (cut, len(text), text[max(0, cut - 40):cut], done.stderr))
        done = subprocess.run(["sh", "-s"], input=text[:whole], env=env, capture_output=True, text=True)
        self.assert_installed(done)

    def test_the_checksum_does_not_depend_on_the_temporary_folder_name(self):
        scratch = self.tmp / "with\\backslash"
        scratch.mkdir()
        self.assert_installed(self.run_script(env={"TMPDIR": str(scratch)}))
        self.assertEqual(list(scratch.iterdir()), [])

    def test_nothing_is_left_in_the_temporary_folder(self):
        scratch = self.tmp / "scratch"
        scratch.mkdir()
        self.assert_installed(self.run_script(env={"TMPDIR": str(scratch)}))
        self.assertEqual(list(scratch.iterdir()), [])
        # And when it stops at a check, with its downloads made.
        (self.release / ARCHIVE).write_bytes(b"not the package that was signed")
        done = self.run_script(env={"TMPDIR": str(scratch)})
        self.assertIn("but SHA256SUMS says", done.stderr)
        self.assertEqual(list(scratch.iterdir()), [])

    def test_the_old_package_comes_back_when_the_new_one_cannot_take_its_place(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        # The script's second `mv` fails: by then the old package has been moved aside.
        calls = self.tmp / "mv-calls"
        fake_mv = self.fake_bin / "mv"
        fake_mv.write_text('#!/bin/sh\necho call >> "%s"\n'
                           '[ "$(wc -l < "%s")" -ne 2 ] || { echo "mv: planted failure" >&2; exit 1; }\n'
                           'exec "%s" "$@"\n' % (calls, calls, shutil.which("mv")))
        fake_mv.chmod(0o755)
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertIn("mv: planted failure", done.stderr)
        self.assertEqual(run_tool([str(self.bin / "rattle"), "hello"]), "fake rattle hello\n")
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), [PACKAGE])
        # The two renames of the swap, and the one that put the old package back.
        self.assertEqual(len(calls.read_text().splitlines()), 3)

    def test_a_failed_restore_keeps_the_backup_until_an_install_succeeds(self):
        self.assert_installed(self.run_script())
        replacement = FAKE_RATTLE + "# second version\n"
        self.publish(tar_gz(good_entries(rattle=replacement)))
        # Neither the new package nor the old one can move into place.
        move = self.fake_bin / "mv"
        move.write_text('#!/bin/sh\n[ "$2" != "$HOME/.rattle/%s" ] || exit 1\nexec "%s" "$@"\n'
                        % (PACKAGE, shutil.which("mv")))
        move.chmod(0o755)
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0)
        backup, = self.home.glob(".%s.old.*" % PACKAGE)
        with self.subTest("the warning says where the old package went"):
            self.assertIn("could not restore the package", done.stderr)
            self.assertIn(str(backup), done.stderr)
        # A second failed install must not sweep away the only remaining copy.
        retry = self.run_script()
        self.assertNotEqual(retry.returncode, 0)
        self.assertFalse((self.home / PACKAGE).exists())
        self.assertTrue((backup / "rattle").is_file(), retry.stderr)
        self.assertEqual((backup / "rattle").read_text(), FAKE_RATTLE)
        move.unlink()
        self.assert_installed(self.run_script())
        self.assertEqual((self.home / PACKAGE / "rattle").read_text(), replacement)
        self.assertFalse(backup.exists())

    def test_failure_to_make_either_link_leaves_the_old_links_and_package(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        fake = self.fake_bin / "ln"
        fake.write_text('#!/bin/sh\ncase $3 in */"$FAIL_TOOL") echo "ln: planted failure" >&2; exit 1 ;; esac\n'
                        'exec "%s" "$@"\n' % shutil.which("ln"))
        fake.chmod(0o755)
        tools = ("cargo-rattle", "rattle")
        for tool in tools:
            with self.subTest(tool=tool):
                folder = self.tmp / tool
                folder.mkdir()
                for name in tools:
                    (folder / name).symlink_to(elsewhere)
                done = self.run_script(extra=["--bin-dir", str(folder)], env={"FAIL_TOOL": tool})
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertIn("ln: planted failure", done.stderr)
                self.assertEqual(sorted(p.name for p in folder.iterdir()), list(tools))
                for name in tools:
                    self.assertEqual(os.readlink(folder / name), str(elsewhere))
                self.assertEqual(list(elsewhere.iterdir()), [])
                self.assertEqual(run_tool([str(self.bin / "rattle")]), "fake rattle\n")
                self.assertEqual(list(self.home.iterdir()), [self.home / PACKAGE])

    def test_a_signal_after_replacing_the_links_restores_both_names(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        folder = self.tmp / "other-bin"
        folder.mkdir()
        link = folder / "cargo-rattle"
        link.symlink_to(self.release)
        sent = self.tmp / "sent"
        fake = self.fake_bin / "mv"
        fake.write_text('#!/bin/sh\n"%s" "$@" || exit\n'
                        'if [ "$2" = "$INTERRUPT_AT" ] && [ ! -e "$SENT" ]; then\n'
                        '  : > "$SENT"; kill -TERM "$PPID"; exit 1\nfi\n' % shutil.which("mv"))
        fake.chmod(0o755)
        done = self.run_script(extra=["--bin-dir", str(folder)], env={"INTERRUPT_AT": str(link), "SENT": str(sent)})
        self.assertTrue(sent.exists(), done.stderr)
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertEqual(list(folder.iterdir()), [link])
        self.assertEqual(os.readlink(link), str(self.release))
        self.assertEqual(run_tool([str(self.bin / "rattle")]), "fake rattle\n")
        self.assertEqual(list(self.home.iterdir()), [self.home / PACKAGE])

    def test_both_commands_must_be_executable_at_the_destination(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        fake = self.fake_bin / "cp"
        fake.write_text('#!/bin/sh\n"%s" "$@" || exit\nchmod 644 "$3/$TOOL"\n' % shutil.which("cp"))
        fake.chmod(0o755)
        for tool in ("rattle", "cargo-rattle"):
            with self.subTest(tool=tool):
                done = self.run_script(env={"TOOL": tool})
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertIn("has no %s/%s executable" % (PACKAGE, tool), done.stderr)
                self.assertEqual(run_tool([str(self.bin / "rattle")]), "fake rattle\n")
                self.assertEqual(list(self.home.iterdir()), [self.home / PACKAGE])

    def test_a_signal_between_the_two_renames_puts_the_old_package_back(self):
        self.assert_installed(self.run_script())
        self.publish(tar_gz(good_entries(rattle="#!/bin/sh\necho 'new rattle'\n")))
        # As Ctrl-C between the swap's two renames: the first `mv` moves the old package aside, then the
        # signal comes to the script and to its `mv`, which ends with a failure. And as Ctrl-C pressed
        # again: from then on every `rm`, which only the cleaning up runs, brings another signal.
        signalled = self.tmp / "signalled"
        fake_mv = self.fake_bin / "mv"
        fake_mv.write_text('#!/bin/sh\n[ ! -e "%s" ] || exec "%s" "$@"\n"%s" "$@" || exit\n: > "%s"\n'
                           'kill -TERM "$PPID"\nexit 1\n' % (signalled, shutil.which("mv"), shutil.which("mv"), signalled))
        fake_rm = self.fake_bin / "rm"
        fake_rm.write_text('#!/bin/sh\n[ ! -e "%s" ] || kill -TERM "$PPID"\nexec "%s" "$@"\n'
                           % (signalled, shutil.which("rm")))
        for fake in (fake_mv, fake_rm):
            fake.chmod(0o755)
        scratch = self.tmp / "scratch"
        scratch.mkdir()
        done = self.run_script(env={"TMPDIR": str(scratch)})
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertTrue(signalled.exists(), done.stderr)
        self.assertEqual(run_tool([str(self.bin / "rattle"), "hello"]), "fake rattle hello\n")
        self.assertEqual(sorted(p.name for p in self.home.iterdir()), [PACKAGE])
        self.assertEqual(list(scratch.iterdir()), [])

    def test_a_script_with_no_release_key_refuses(self):
        # Emptied here, so the test means the same once the tree's copy has a key.
        script = self.tmp / "install-no-key.sh"
        script.write_text(with_release_key(""))
        done = self.run_script(script=script)
        self.assert_refused(done, "has no release key yet")

    def test_a_package_missing_from_sha256sums_is_refused(self):
        archive = (self.release / ARCHIVE).read_bytes()
        self.publish(archive, sums="%s  rattle-arm64-macos.tar.gz\n" % hashlib.sha256(archive).hexdigest())
        self.assert_refused(self.run_script(), "has no line for " + ARCHIVE)

    def test_two_lines_for_the_package_are_refused(self):
        archive = (self.release / ARCHIVE).read_bytes()
        line = "%s  %s\n" % (hashlib.sha256(archive).hexdigest(), ARCHIVE)
        self.publish(archive, sums=line + line)
        self.assert_refused(self.run_script(), "more than one line")

    def test_an_entry_outside_the_package_is_refused_even_when_signed(self):
        self.publish(tar_gz(good_entries() + [("../escaped", b"x", 0o644, "file")]))
        self.assert_refused(self.run_script(), "outside " + PACKAGE)

    def test_a_dot_dot_inside_the_package_is_refused(self):
        self.publish(tar_gz(good_entries() + [(PACKAGE + "/../escaped", b"x", 0o644, "file")]))
        done = self.run_script()
        # busybox tar lists such an entry by the name it would unpack it under, which is outside the package.
        self.assert_refused(done, "with .." if "with .." in done.stderr else "outside %s/" % PACKAGE)

    def test_a_link_or_a_pipe_in_the_package_is_refused(self):
        for kind, target in (("symlink", "/etc/passwd"), ("hardlink", PACKAGE + "/rattle"), ("fifo", None)):
            with self.subTest(kind=kind):
                self.publish(tar_gz(good_entries() + [(PACKAGE + "/std/odd", target, 0o644, kind)]))
                self.assert_refused(self.run_script(), "holds something other than files and folders")

    @unittest.skipUnless(shutil.which("busybox"), "no busybox on this machine")
    def test_with_busybox_tar_a_release_installs_and_a_hard_link_is_refused(self):
        # busybox tar, as on Alpine, lists a hard link as a file: only the target after its name shows it.
        fake = self.fake_bin / "tar"
        fake.write_text('#!/bin/sh\nexec busybox tar "$@"\n')
        fake.chmod(0o755)
        self.assert_installed(self.run_script())
        shutil.rmtree(self.tmp / "home")
        self.publish(tar_gz(good_entries() + [(PACKAGE + "/std/link", PACKAGE + "/rattle", 0o644, "hardlink")]))
        self.assert_refused(self.run_script(), "holds something other than files and folders")

    def test_a_link_that_shows_only_once_unpacked_is_refused(self):
        # A tar whose listing shows nothing of a link that it then makes: what came out is looked at too.
        real = shutil.which("tar")
        for kind, make in (("symlink", 'ln -s /etc/passwd "$into/%s/std/hidden"' % PACKAGE),
                           ("hard link", 'ln "$into/%s/rattle" "$into/%s/std/twin"' % (PACKAGE, PACKAGE))):
            with self.subTest(kind=kind):
                fake = self.fake_bin / "tar"
                fake.write_text('#!/bin/sh\n"%s" "$@" || exit\ncase $1 in -xzf) into=$(pwd); %s ;; esac\n' % (real, make))
                fake.chmod(0o755)
                self.assert_refused(self.run_script(), "unpacked into something other than files and folders")

    def test_a_package_with_no_compiler_is_refused(self):
        self.publish(tar_gz([e for e in good_entries() if not e[0].endswith("/rattle")]))
        self.assert_refused(self.run_script(), "has no %s/rattle" % PACKAGE)
        self.assertFalse(self.home.exists())

    def test_a_package_without_an_executable_cargo_rattle_is_refused(self):
        entries = [e for e in good_entries() if not e[0].endswith("/cargo-rattle")]
        for replacement in ([], [(PACKAGE + "/cargo-rattle", b"no execute bit", 0o644, "file")]):
            with self.subTest(replacement=replacement):
                self.publish(tar_gz(entries + replacement))
                self.assert_refused(self.run_script(), "has no %s/cargo-rattle" % PACKAGE)
                if not replacement:
                    self.assertFalse(self.home.exists())

    def test_an_unknown_platform_is_refused(self):
        for os_name, arch in [("Linux", "riscv64"), ("Linux", "aarch64"), ("FreeBSD", "amd64"), ("Plan9", "x86_64")]:
            with self.subTest(os=os_name, arch=arch):
                self.assert_refused(self.run_script(os_name, arch), "there is no package for %s on %s" % (os_name, arch))

    def test_macos_is_refused_with_its_issue(self):
        for arch in ("arm64", "x86_64"):
            with self.subTest(arch=arch):
                self.assert_refused(self.run_script("Darwin", arch), "#290")

    def test_a_plain_http_address_is_refused(self):
        done = self.run_script(extra=["--base-url", "http://example.invalid/release"])
        self.assert_refused(done, "must start with https:// or file://")

    def test_a_file_in_the_bin_folder_that_is_not_a_link_is_left_alone(self):
        self.bin.mkdir(parents=True)
        (self.bin / "rattle").write_text("mine\n")
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("is not a link", done.stderr)
        self.assertEqual((self.bin / "rattle").read_text(), "mine\n")
        self.assertFalse((self.home / PACKAGE).exists())

    def test_an_unrelated_file_or_folder_at_the_package_path_is_left_alone(self):
        for kind in ("file", "folder", "link"):
            with self.subTest(kind=kind):
                home = self.tmp / kind
                home.mkdir()
                target = home / PACKAGE
                if kind == "link":
                    target.symlink_to(self.release)
                if kind == "folder":
                    target.mkdir()
                mine = target if kind == "file" else target / "mine"
                mine.write_text("mine")
                done = self.run_script(extra=["--home", str(home)])
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertIn("not installed by this script", done.stderr)
                self.assertEqual(mine.read_text(), "mine")
                self.assertEqual(target.is_symlink(), kind == "link")
                self.assertFalse(os.path.lexists(self.bin / "rattle"))

    def test_lookalikes_of_a_stopped_runs_folders_are_left_alone(self):
        self.assert_installed(self.run_script())
        # Even a copy of the installation with a longer name may be someone's own backup.
        backup = self.home / (".%s.old.backup.4194999" % PACKAGE)
        shutil.copytree(self.home / PACKAGE, backup)
        mine = self.home / (".%s.new.4194999" % PACKAGE)
        mine.mkdir()
        (mine / "notes").write_text("mine")
        link = self.home / (".%s.old.4194998" % PACKAGE)
        link.symlink_to(backup)
        named = self.home / (".%s.old.4194999.mine" % PACKAGE)
        shutil.copytree(self.home / PACKAGE, named)
        self.assert_installed(self.run_script())
        self.assertTrue((named / "rattle").is_file())
        self.assertTrue((backup / "rattle").is_file())
        self.assertEqual((mine / "notes").read_text(), "mine")
        self.assertTrue(link.is_symlink())

    def test_a_missing_folder_before_dot_dot_cannot_hide_a_file(self):
        for option, name in (("--home", PACKAGE), ("--bin-dir", "rattle")):
            with self.subTest(option=option):
                parent = self.tmp / option
                parent.mkdir()
                mine = parent / name
                mine.write_text("mine")
                done = self.run_script(extra=[option, str(parent / "missing" / "..")])
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertEqual(mine.read_text(), "mine")
                self.assertFalse((parent / "missing").exists())
                self.assertFalse((self.home / PACKAGE).exists())

    def test_the_install_marker_must_be_a_file_for_this_platform(self):
        self.publish(tar_gz(good_entries() + [(PACKAGE + "/.rattle-install", b"mine", 0o644, "file")]))
        self.assert_refused(self.run_script(), "holds .rattle-install")
        self.publish(tar_gz(good_entries()))
        self.assert_installed(self.run_script())
        marker = self.home / PACKAGE / ".rattle-install"
        self.assertEqual(marker.read_text(), PACKAGE + "\n")
        marker.write_text("rattle-another-platform\n")
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertIn("not installed by this script", done.stderr)
        self.assertEqual(marker.read_text(), "rattle-another-platform\n")
        elsewhere = self.tmp / "marker"
        marker.rename(elsewhere)
        elsewhere.write_text(PACKAGE + "\n")
        marker.symlink_to(elsewhere)
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertIn("not installed by this script", done.stderr)
        self.assertTrue(marker.is_symlink())

    def test_a_reused_name_does_not_let_the_script_take_a_file(self):
        self.assert_installed(self.run_script())
        # The names also have the random part of the download folder's, which this stand-in fixes.
        fake = self.fake_bin / "mktemp"
        fake.write_text('#!/bin/sh\ncase $2 in */rattle-install.XXXXXX) mkdir "${2%%XXXXXX}aB3xyz" && echo "${2%%XXXXXX}aB3xyz" ;; '
                        '*) exec "%s" "$@" ;; esac\n' % shutil.which("mktemp"))
        fake.chmod(0o755)
        for kind in ("new", "old"):
            with self.subTest(kind=kind):
                # exec keeps this shell's process number, so the file has this run's exact name.
                prefix = self.home / (".%s.%s." % (PACKAGE, kind))
                done = subprocess.run(["sh", "-c", 'echo mine > "$1$$.aB3xyz" || exit 1; shift; exec sh "$@"',
                                       "prepare", str(prefix), str(self.script), "--base-url", self.release.as_uri()],
                                      env=self.environment(), capture_output=True, text=True)
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertEqual([p.read_text() for p in self.home.glob(prefix.name + "*")], ["mine\n"])
                self.assertEqual(run_tool([str(self.bin / "rattle")]), "fake rattle\n")

    def test_a_bin_folder_in_the_package_is_refused_before_creating_either(self):
        for path in ("home/" + PACKAGE, "home/" + PACKAGE + "/bin",
                     "alias/./home/" + PACKAGE, "alias/child/../home/" + PACKAGE, "nested/../home/" + PACKAGE):
            with self.subTest(path=path):
                parent = Path(tempfile.mkdtemp(dir=self.tmp))
                (parent / "alias").symlink_to(".")
                (parent / "child").mkdir()
                (parent / "nested").symlink_to("alias/child")
                home = parent / "home"
                done = self.run_script(extra=["--home", str(home), "--bin-dir", "%s/%s" % (parent, path)])
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertIn("overlap", done.stderr)
                self.assertFalse(home.exists())

    def test_a_home_below_a_link_to_be_installed_is_refused(self):
        done = self.run_script(extra=["--home", str(self.bin / "cargo-rattle" / "home")])
        self.assertNotEqual(done.returncode, 0, done.stderr)
        self.assertIn("overlap", done.stderr)
        self.assertFalse(self.bin.exists())

    def test_a_home_reached_through_a_bin_link_is_refused(self):
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        self.bin.mkdir(parents=True)
        link = self.bin / "rattle"
        link.symlink_to(elsewhere)
        alias = self.tmp / "alias"
        alias.symlink_to(link)
        for entry in (link, alias):
            with self.subTest(entry=entry):
                done = self.run_script(extra=["--home", str(entry / "home")])
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertIn("overlap", done.stderr)
        self.assertEqual(os.readlink(link), str(elsewhere))
        self.assertEqual(list(elsewhere.iterdir()), [])

    def test_a_bin_folder_reached_through_the_old_package_is_refused(self):
        self.assert_installed(self.run_script())
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        link = self.home / PACKAGE / "bin"
        link.symlink_to(elsewhere)
        alias = self.tmp / "alias"
        alias.symlink_to(link)
        for entry in (link, alias):
            with self.subTest(entry=entry):
                done = self.run_script(extra=["--bin-dir", str(entry)])
                self.assertNotEqual(done.returncode, 0, done.stderr)
                self.assertIn("overlap", done.stderr)
        self.assertEqual(os.readlink(link), str(elsewhere))
        self.assertEqual(list(elsewhere.iterdir()), [])


class ThisMachineTest(unittest.TestCase):
    """The real `uname`: x86-64 Linux gets past the platform, and macOS is refused."""

    def test_this_machine(self):
        with tempfile.TemporaryDirectory() as tmp:
            # With its key emptied, the script stops at the first check after the
            # platform, whatever the tree's copy holds.
            script = Path(tmp) / "install.sh"
            script.write_text(with_release_key(""))
            env = dict(os.environ, HOME=tmp)
            done = subprocess.run(["sh", str(script), "--base-url", Path(tmp).as_uri()], env=env,
                                  capture_output=True, text=True, stdin=subprocess.DEVNULL)
            self.assertNotEqual(done.returncode, 0)
            system, machine = os.uname().sysname, os.uname().machine
            if system == "Darwin":
                self.assertIn("no package for macOS yet", done.stderr)
            elif system == "Linux" and machine == "x86_64":
                self.assertIn("has no release key yet", done.stderr)
            else:
                self.assertIn("there is no package for", done.stderr)


class ReleaseKeyLineTest(unittest.TestCase):
    """The RELEASE_KEY line as it is in the tree, which every other test replaces."""

    def test_the_line_in_the_tree_is_empty_or_one_public_key(self):
        self.assertIsNone(release_key_problem(SCRIPT.read_text()))

    def test_an_empty_line_and_a_real_key_are_accepted(self):
        with tempfile.TemporaryDirectory() as tmp:
            _, public = make_key(Path(tmp), "release")
        self.assertIsNone(release_key_problem(with_release_key("")))
        self.assertIsNone(release_key_problem(with_release_key(public)))

    def test_a_line_that_is_not_a_key_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            _, public = make_key(Path(tmp), "release")
        text = with_release_key(public)
        line = "RELEASE_KEY='%s'" % public
        for name, bad in [
            ("double quotes", text.replace(line, 'RELEASE_KEY="%s"' % public)),
            ("no closing quote", text.replace(line, line[:-1])),
            ("two lines", text.replace(line, line + "\n" + line)),
            ("no line", text.replace(line + "\n", "")),
            ("a comment after the quote", text.replace(line, line + " # the release key")),
            ("a space before the key", with_release_key(" " + public)),
            ("two spaces in the key", with_release_key(public.replace(" ", "  ", 1))),
            ("not a key", with_release_key("ssh-ed25519 AAAA")),
        ]:
            with self.subTest(name):
                self.assertNotEqual(bad, text)
                self.assertIsNotNone(release_key_problem(bad))

    def test_the_tests_replace_the_key_only_in_a_script_with_one_key_line(self):
        text = SCRIPT.read_text()
        line = KEY_LINE.search(text).group(0) + "\n"
        for name, bad in [("two lines", text.replace(line, line + line)), ("no line", text.replace(line, ""))]:
            with self.subTest(name):
                self.assertNotEqual(bad, text)
                with self.assertRaises(AssertionError):
                    with_release_key("", bad)


if __name__ == "__main__":
    unittest.main()
