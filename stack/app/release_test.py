# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The example release workflow (release.yml), run step by step with bash.

The Build step is replaced by files the test writes, and `gh` by a stand-in
that keeps the release in a folder, so nothing reaches GitHub. Each test
checks that a release is published only when every built file and its sum are
in it, and that the job stops before publishing otherwise.

Run: python3 -B stack/app/release_test.py (Linux or macOS, with bash and sha256sum).
"""

import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
WORKFLOW = HERE / "release.yml"

# A stand-in for `gh release create|download|edit`. The release lives in
# $FAKE_RELEASE; a file named there `.draft` marks it a draft. FAKE_UPLOAD may
# say `drop NAME` or `change NAME`, to model an upload that went wrong.
GH = r"""#!/usr/bin/env bash
set -euo pipefail
echo "$*" >> "$FAKE_RELEASE.calls"
[ "$1" = release ] || { echo "gh stand-in: $*" >&2; exit 2; }
case "$2" in
  create)
    [ ! -e "$FAKE_RELEASE" ] || { echo "release exists" >&2; exit 1; }
    mkdir "$FAKE_RELEASE"
    shift 3
    while [ $# -gt 0 ]; do
      case "$1" in
        --draft) touch "$FAKE_RELEASE/.draft"; shift ;;
        --verify-tag) shift ;;
        --title) shift 2 ;;
        *) cp -- "$1" "$FAKE_RELEASE/"; shift ;;
      esac
    done
    case "${FAKE_UPLOAD:-}" in
      drop\ *) rm -- "$FAKE_RELEASE/${FAKE_UPLOAD#drop }" ;;
      change\ *) printf x >> "$FAKE_RELEASE/${FAKE_UPLOAD#change }" ;;
    esac ;;
  download)
    [ "$4" = --dir ] || exit 2
    for f in "$FAKE_RELEASE"/*; do cp -- "$f" "$5/"; done ;;
  edit)
    [ "$4" = --draft=false ] || exit 2
    rm "$FAKE_RELEASE/.draft" ;;
  *) echo "gh stand-in: $*" >&2; exit 2 ;;
esac
"""


def steps(text):
    """Each step of the one job, in order, as (name, run script)."""
    found = []
    for block in re.split(r"(?m)^      - ", text.split("\n    steps:\n", 1)[1])[1:]:
        name = re.search(r"(?m)^(?:name: |\s+name: )(.+)$", block)
        run = re.search(r"(?m)^        run: (.*)$", block)
        if not run:
            found.append((name[1] if name else "uses", None))
            continue
        if run[1] == "|":
            lines = block[run.end() + 1:].split("\n")
            body = []
            for line in lines:
                if line.strip() and not line.startswith("          "):
                    break
                body.append(line[10:])
            script = "\n".join(body).strip() + "\n"
        else:
            script = run[1] + "\n"
        found.append((name[1], script))
    return found


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


class Release(unittest.TestCase):
    def setUp(self):
        self.text = WORKFLOW.read_text()
        self.steps = steps(self.text)
        self.dir = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        self.work = self.dir / "repo"
        self.temp = self.dir / "temp"
        self.bin = self.dir / "bin"
        for d in (self.work, self.temp, self.bin):
            d.mkdir()
        (self.bin / "gh").write_text(GH)
        (self.bin / "gh").chmod(0o755)
        self.release = self.dir / "release"

    def build(self, files):
        for path, data in files.items():
            (self.work / path).parent.mkdir(parents=True, exist_ok=True)
            (self.work / path).write_bytes(data)

    def run_job(self, files, upload=""):
        """Run every step after Build, as Actions does: stop at the first that fails."""
        env = {**os.environ, "FILES": files, "TAG": "v1.0", "RUNNER_TEMP": str(self.temp),
               "GITHUB_WORKSPACE": str(self.work), "FAKE_RELEASE": str(self.release),
               "FAKE_UPLOAD": upload, "PATH": f"{self.bin}{os.pathsep}{os.environ['PATH']}"}
        ran = []
        for name, script in self.steps:
            if script is None or name == "Build":
                continue
            done = subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script],
                                  cwd=self.work, env=env, capture_output=True, text=True)
            ran.append(name)
            if done.returncode:
                return ran, done.stdout + done.stderr
        return ran, None

    def published(self):
        return self.release.is_dir() and not (self.release / ".draft").exists()

    def test_the_steps_are_build_sums_upload_check_publish(self):
        self.assertEqual([n for n, _ in self.steps],
                         ["uses", "Build", "Write SHA256SUMS", "Upload to a draft release", "Check the release",
                          "Publish the release"])
        self.assertIn("--draft", dict(self.steps)["Upload to a draft release"])
        self.assertNotIn("continue-on-error", self.text)

    def test_every_built_file_is_published_with_its_sum(self):
        self.build({"target/release/hello": b"hello\n", "dist/hello.deb": b"deb"})
        ran, failed = self.run_job("target/release/hello\ndist/hello.deb\n")
        self.assertIsNone(failed)
        self.assertTrue(self.published())
        self.assertEqual(sorted(p.name for p in self.release.iterdir()), ["SHA256SUMS", "hello", "hello.deb"])
        sums = (self.release / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(sorted(sums), sorted([f"{sha256(self.work / 'dist/hello.deb')}  hello.deb",
                                               f"{sha256(self.work / 'target/release/hello')}  hello"]))

    def test_a_file_that_was_not_built_stops_it_before_any_release(self):
        self.build({"target/release/hello": b"hello\n"})
        ran, failed = self.run_job("target/release/hello\ndist/hello.deb\n")
        self.assertEqual(ran, ["Write SHA256SUMS"])
        self.assertIn("dist/hello.deb was not built", failed)
        self.assertFalse(self.release.exists())

    def test_an_empty_file_stops_it(self):
        self.build({"target/release/hello": b""})
        ran, failed = self.run_job("target/release/hello\n")
        self.assertIn("was not built", failed)
        self.assertFalse(self.release.exists())

    def test_no_file_at_all_stops_it(self):
        ran, failed = self.run_job("\n")
        self.assertIn("names no file", failed)
        self.assertFalse(self.release.exists())

    def test_two_files_of_one_name_stop_it(self):
        self.build({"linux/hello": b"1", "mac/hello": b"2"})
        ran, failed = self.run_job("linux/hello\nmac/hello\n")
        self.assertIn("two files to publish are named hello", failed)
        self.assertFalse(self.release.exists())

    def test_a_file_missing_from_the_release_keeps_it_a_draft(self):
        self.build({"target/release/hello": b"hello\n", "dist/hello.deb": b"deb"})
        ran, failed = self.run_job("target/release/hello\ndist/hello.deb\n", upload="drop hello.deb")
        self.assertEqual(ran[-1], "Check the release")
        self.assertIn("does not hold the files", failed)
        self.assertFalse(self.published())

    def test_a_missing_sum_keeps_it_a_draft(self):
        self.build({"target/release/hello": b"hello\n"})
        ran, failed = self.run_job("target/release/hello\n", upload="drop SHA256SUMS")
        self.assertEqual(ran[-1], "Check the release")
        self.assertFalse(self.published())

    def test_a_changed_sum_keeps_it_a_draft(self):
        self.build({"target/release/hello": b"hello\n"})
        ran, failed = self.run_job("target/release/hello\n", upload="change SHA256SUMS")
        self.assertIn("SHA256SUMS is not the one that was written", failed)
        self.assertFalse(self.published())

    def test_a_file_changed_on_the_way_keeps_it_a_draft(self):
        self.build({"target/release/hello": b"hello\n"})
        ran, failed = self.run_job("target/release/hello\n", upload="change hello")
        self.assertEqual(ran[-1], "Check the release")
        self.assertIn("FAILED", failed)
        self.assertFalse(self.published())


if __name__ == "__main__":
    if os.name == "nt" or not (shutil.which("bash") and shutil.which("sha256sum")):
        print("release_test.py: needs Linux or macOS, with bash and sha256sum; skipped")
        sys.exit(0)
    unittest.main()
