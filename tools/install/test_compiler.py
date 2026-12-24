# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Exercise the release workflow offline with local API replies and test files."""
import hashlib
import json
import os
import subprocess
import tempfile
import textwrap
import unittest
import zipfile
from pathlib import Path

WORKFLOW = Path(__file__).resolve().parents[2] / ".github/workflows/release.yml"
SHA = "a" * 40
SOURCE = "stages 2 to 5"
LAST = "with the last compiler"
CALLED = LAST + " / compiler"
# Apply the step's real filters. Simulate an API error after an apparently good page.
GH = r"""#!/bin/bash
set -eu
echo "$*" >> calls
case "$*" in
  "api repos/test/repo/actions/artifacts/91/zip") exec cat compiler.zip ;;
esac
[[ $1 == api && $2 == --paginate && $4 == --jq ]]
case "$3" in
  *"/workflows/bootstrap.yml/runs?"*"&event=workflow_dispatch&"*) page=manual ;;
  *"/workflows/bootstrap.yml/runs?"*"&event=schedule&"*) page=scheduled ;;
  */runs/*/attempts/1/jobs\?*) page=${3#*/runs/}; page=${page%%/*} ;;
  */runs/42/artifacts\?*) page=recent ;;
  */runs/41/artifacts\?*) page=assets ;;
  *) exit 2 ;;
esac
jq -r "$5" "$page.json"
[[ $page != "$FAIL_AFTER" ]]
"""


def job(name, *steps, conclusion="success"):
    return {"name": name, "conclusion": conclusion,
            "steps": [{"name": step, "conclusion": "success"} for step in steps]}


class Compiler(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.binary = self.root / "rattle/build/rattle"
        self.temp = self.root / "temp"
        self.temp.mkdir()
        gh = self.root / "gh"
        gh.write_text(GH)
        gh.chmod(0o755)
        with zipfile.ZipFile(self.root / "compiler.zip", "w") as archive:
            archive.writestr("rattle", "from source")
        digest = hashlib.sha256((self.root / "compiler.zip").read_bytes()).hexdigest()
        self.record = f"Compiler artifact 91 {digest}"
        self.page("assets", artifacts=[{"name": "rattle-" + SHA, "id": 91, "expired": False}])
        self.page("41", jobs=[job(LAST, conclusion="skipped"), job(SOURCE, self.record)])

    def page(self, name, **fields):
        (self.root / (name + ".json")).write_text(json.dumps(fields))

    def take(self, *, manual=(42, 41), scheduled=(), fail_after="", change=None):
        for name, event, ids in [("manual", "workflow_dispatch", manual), ("scheduled", "schedule", scheduled)]:
            runs = [dict(id=i, head_sha=SHA, event=event, conclusion="success", run_attempt=1) for i in ids]
            if runs and change:
                runs[0].update(change)
            self.page(name, workflow_runs=runs)
        text = WORKFLOW.read_text().split("      - name: Take the compiler that bootstrap.yml", 1)[1]
        shell = text.split("        run: |\n", 1)[1].split("\n      - ", 1)[0]
        env = dict(os.environ, PATH=f"{self.root}:/usr/bin:/bin:/sbin", TAG="v1", GITHUB_SHA=SHA,
                   GH_REPO="test/repo", RUNNER_TEMP=str(self.temp), FAIL_AFTER=fail_after,
                   GITHUB_OUTPUT=str(self.root / "outputs"),
                   GITHUB_STEP_SUMMARY=str(self.root / "summary"), GITHUB_SERVER_URL="https://example.org")
        return subprocess.run(["bash", "-e", "-c", textwrap.dedent(shell)], cwd=self.root, env=env,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=15)

    def refuses(self, message, *, downloaded=False, **options):
        run = self.take(**options)
        self.assertNotEqual(run.returncode, 0, run.stdout)
        self.assertIn(message, run.stdout)
        self.assertFalse(self.binary.exists())
        self.assertEqual("/artifacts/91/zip" in (self.root / "calls").read_text(), downloaded)

    def test_bootstrap_records_the_upload_in_the_expected_job(self):
        text = WORKFLOW.with_name("bootstrap.yml").read_text()
        self.assertIn("  last:\n    name: " + LAST + "\n", text)
        last = text.split("\n  last:\n", 1)[1].split("\n  first:\n", 1)[0]
        self.assertIn("    uses: ./.github/workflows/last-compiler.yml\n", last)
        called = WORKFLOW.with_name("last-compiler.yml").read_text()
        self.assertIn("  build:\n    name: compiler\n", called)
        second = text.split("\n  second:\n", 1)[1].split("\n  same:\n", 1)[0]
        self.assertIn("    name: " + SOURCE + "${{ matrix.suffix }}\n", second)
        upload = second.split("      - uses: actions/upload-artifact@", 1)[1].split("\n      - ", 1)
        self.assertIn("        id: compiler\n", upload[0])
        self.assertIn("          name: rattle-${{ github.sha }}${{ matrix.suffix }}\n", upload[0])
        self.assertEqual(upload[1].splitlines()[0],
                         "name: Compiler artifact ${{ steps.compiler.outputs.artifact-id }} "
                         "${{ steps.compiler.outputs.artifact-digest }}")

    def test_no_fallback_from_a_missing_expired_or_replaced_upload(self):
        self.page("42", jobs=[job(SOURCE, self.record)])
        asset = {"name": "rattle-" + SHA, "id": 91, "expired": False}
        for rows, message in (([], "has no artifact"), ([dict(asset, expired=True)], "has expired"),
                              ([dict(asset, id=92)], "does not have exactly one"),
                              ([asset, asset], "does not have exactly one")):
            with self.subTest(rows=rows):
                self.page("recent", artifacts=rows)
                self.refuses(message)
                self.assertNotIn("/runs/41/", (self.root / "calls").read_text())

    def test_a_changed_zip_is_rejected_before_extraction(self):
        with zipfile.ZipFile(self.root / "compiler.zip", "w") as archive:
            archive.writestr("rattle", "changed")
        self.refuses("does not match the SHA-256", downloaded=True, manual=(41,))
        self.assertFalse((self.temp / "rattle").exists())

    def test_only_the_compiler_may_be_in_the_zip(self):
        with zipfile.ZipFile(self.root / "compiler.zip", "a") as archive:
            archive.writestr("extra", "another file")
        digest = hashlib.sha256((self.root / "compiler.zip").read_bytes()).hexdigest()
        self.page("41", jobs=[job(SOURCE, f"Compiler artifact 91 {digest}")])
        self.refuses("must contain just the file rattle", downloaded=True, manual=(41,))
        self.assertFalse((self.temp / "rattle").exists())

    def test_a_partial_list_of_runs_or_uploads_is_rejected(self):
        for page, message in (("manual", "Could not list runs"), ("scheduled", "Could not list runs"),
                              ("assets", "Could not list the artifacts")):
            with self.subTest(page=page):
                self.refuses(message, manual=(41,), fail_after=page)

    def test_a_second_attempt_and_a_pull_request_do_not_qualify(self):
        for change in ({"run_attempt": 2}, {"event": "pull_request"}, {"head_sha": "b" * 40}):
            with self.subTest(change=change):
                self.refuses("from=source", manual=(41,), change=change)
                self.assertNotIn("/runs/41/", (self.root / "calls").read_text())

    def test_a_newer_scheduled_source_build_wins_over_a_manual_one(self):
        self.page("42", jobs=[job(SOURCE, self.record)])
        self.page("recent", artifacts=[{"name": "rattle-" + SHA, "id": 91, "expired": False}])
        run = self.take(manual=(41,), scheduled=(42,))
        self.assertEqual(run.returncode, 0, run.stdout)
        calls = (self.root / "calls").read_text()
        self.assertIn("/runs/42/artifacts?", calls)
        self.assertNotIn("/runs/41/", calls)
        self.assertEqual((self.root / "outputs").read_text(), "run=42\n")

    def test_newer_cached_build_does_not_hide_a_manual_source_build(self):
        self.page("42", jobs=[job(LAST), job(SOURCE, conclusion="skipped")])
        run = self.take()
        self.assertEqual(run.returncode, 0, run.stdout)
        self.assertEqual(self.binary.read_bytes(), b"from source")

    def test_newer_cached_build_does_not_hide_a_scheduled_source_build(self):
        self.page("42", jobs=[job(CALLED)])
        run = self.take(manual=(42,), scheduled=(41,))
        self.assertEqual(run.returncode, 0, run.stdout)
        self.assertEqual(self.binary.read_bytes(), b"from source")
        self.assertEqual((self.root / "outputs").read_text(), "run=41\n")

    def test_only_a_cached_build(self):
        for name in (LAST, CALLED):
            with self.subTest(name=name):
                self.page("42", jobs=[job(name)])
                self.refuses("No scheduled or manual", manual=(42,))

    def test_an_unknown_job_in_the_called_workflow_stops_the_release(self):
        self.page("42", jobs=[job(LAST + " / another job")])
        self.refuses("Expected one compiler artifact ID")
        self.assertNotIn("/runs/41/", (self.root / "calls").read_text())

    def test_no_fallback_for_a_missing_build_record(self):
        self.page("42", jobs=[job(SOURCE)])
        self.refuses("Expected one compiler artifact ID")

    def test_no_fallback_for_an_ambiguous_build(self):
        self.page("recent", artifacts=[{"name": "rattle-" + SHA, "id": 91, "expired": False}])
        for name in (LAST, CALLED):
            with self.subTest(name=name):
                self.page("42", jobs=[job(name), job(SOURCE, self.record)])
                self.refuses("Expected one compiler artifact ID")
                self.assertNotIn("/runs/42/artifacts?", (self.root / "calls").read_text())

    def test_no_fallback_after_a_partial_job_list(self):
        self.page("42", jobs=[job(LAST)])
        self.refuses("Could not read the jobs", fail_after="42")


class Workflow(unittest.TestCase):
    def test_changing_either_compiler_workflow_runs_these_tests(self):
        text = WORKFLOW.with_name("install.yml").read_text()
        paths = text.split("  pull_request:\n    paths:\n", 1)[1].split("  schedule:", 1)[0]
        for name in ("bootstrap.yml", "last-compiler.yml"):
            self.assertIn(f'      - ".github/workflows/{name}"\n', paths)

    def test_the_trial_digest_is_checked_before_reading_the_archive(self):
        # A package with a matching SHA256SUMS but different trial bytes
        # must stop before any attempt to read VERSION from it.
        text = WORKFLOW.read_text().split("      - name: The two files are this tag's package", 1)[1]
        shell = text.split("        run: |\n", 1)[1].split("\n      - ", 1)[0]
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "release"
            folder.mkdir()
            archive = folder / "rattle-x86_64-linux.tar.gz"
            archive.write_bytes(b"changed")
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            (folder / "SHA256SUMS").write_text(f"{digest}  {archive.name}\n")
            env = dict(PATH="/usr/bin:/bin", RUNNER_TEMP=tmp, TESTED=hashlib.sha256(b"tested").hexdigest())
            helpers = 'tar() { touch read-archive; return 1; }\n'
            if not Path("/usr/bin/sha256sum").exists():
                helpers += 'sha256sum() { shasum -a 256 "$@"; }\n'
            run = subprocess.run(["bash", "-e", "-c", helpers + textwrap.dedent(shell)], cwd=tmp, env=env,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=15)
            self.assertNotEqual(run.returncode, 0, run.stdout)
            self.assertFalse((folder / "read-archive").exists(), run.stdout)
            self.assertIn("does not match the tested package", run.stdout)


if __name__ == "__main__":
    unittest.main()
