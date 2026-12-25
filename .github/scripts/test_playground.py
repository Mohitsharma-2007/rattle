# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""stack/playground: the Try it page shows what was recorded, for the sources that are here."""
import json
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAGE = ROOT / "stack/playground"
sys.path.insert(0, str(PAGE))
import record as R  # noqa: E402


class Recording(unittest.TestCase):
    def test_the_recording_is_of_these_sources(self):
        self.assertEqual(R.stale(PAGE), [])

    def copy(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        here = Path(tmp.name) / "playground"
        shutil.copytree(PAGE, here, ignore=shutil.ignore_patterns("__pycache__"))
        return here

    def test_a_changed_source_makes_the_recording_stale(self):
        for path in ("larger/src/main.rt", "larger/specs/Lib.antt", "larger/proofs/Lib.antt", "larger/BUILD.bazel"):
            here = self.copy()
            with (here / "examples" / path).open("a", encoding="utf-8") as f:
                f.write("\n")
            self.assertEqual(R.stale(here), ["larger: its sources changed after its output was recorded"], path)

    def test_a_new_file_or_another_list_makes_it_stale(self):
        here = self.copy()
        (here / "examples/hello/specs").mkdir()
        (here / "examples/hello/specs/Lib.antt").write_text("", encoding="utf-8")
        self.assertEqual(R.stale(here), ["hello: its sources changed after its output was recorded"])
        here = self.copy()
        listed = json.loads((here / "examples.json").read_text(encoding="utf-8"))
        listed[0]["covers"] = "Everything."
        (here / "examples.json").write_text(json.dumps(listed[:2]), encoding="utf-8")
        self.assertEqual(R.stale(here), ["recorded.json and examples.json list different examples",
                                         "hello: examples.json says something else than its recording"])
        (here / "recorded.json").unlink()
        self.assertEqual(R.stale(here), ["there is no recorded.json"])


class Record(unittest.TestCase):
    RUNS = {"name": "a", "expect": "runs", "status": 0}
    REFUSED = {"name": "b", "expect": "refused", "because": "has goals"}

    def test_a_build_has_to_go_as_the_list_says(self):
        self.assertIsNone(R.judge(self.RUNS, True, ""))
        self.assertIn("the build failed", R.judge(self.RUNS, False, "why"))
        self.assertIsNone(R.judge(self.REFUSED, False, "it has goals left"))
        self.assertIn("the build passed", R.judge(self.REFUSED, True, ""))

    def test_a_build_that_broke_for_another_reason_is_no_refusal(self):
        self.assertIn("but not because", R.judge(self.REFUSED, False, "no space left on device"))

    def test_only_the_words_of_the_example_are_recorded(self):
        def step(label, **streams):
            return json.dumps({"id": {"actionCompleted": {"label": label}},
                               "action": {k: {"uri": v} for k, v in streams.items()}})
        texts = {"/a b": "\x1b[1merror\x1b[0m: no\n --> /home/x/.cache/sandbox/linux-sandbox/7/execroot/_main/examples/a/src/main.rt:3\n",
                 "/other": "a warning of the library"}
        events = "\n".join([step("@@rattle//library/std:std", stderr="file:///other"), step("//examples/a:a"),
                            step("@@//examples/a:a", stderr="file:///a%20b"), json.dumps({"id": {"progress": {}}})])
        self.assertEqual(R.said_by(events, "//examples/a:a", texts.get), "error: no\n --> examples/a/src/main.rt:3")


class Page(unittest.TestCase):
    def test_it_has_no_inline_script_and_no_outside_address(self):
        html = (PAGE / "index.html").read_text(encoding="utf-8")
        self.assertEqual(re.findall(r"<script[^>]*>(?!</script>)|\son\w+=|style=", html), [])
        self.assertIn("default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'", html)
        for name in ("index.html", "page.js", "style.css"):
            text = (PAGE / name).read_text(encoding="utf-8").replace("SPDX-License-Identifier", "")
            self.assertNotRegex(text, r"https?://|innerHTML|insertAdjacentHTML|localStorage|sessionStorage|cookie|sendBeacon", name)

    def test_it_says_that_nothing_is_compiled_or_checked_here(self):
        html = (PAGE / "index.html").read_text(encoding="utf-8")
        self.assertIn("Everything below was recorded.", html)
        self.assertIn("No compiler and no proof checker runs in this page", html)


if __name__ == "__main__":
    unittest.main()
