"""Tests for redtest_checklist.py: classes, modules and the --check mode."""

import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import redtest_checklist as r  # noqa: E402


class Classify(unittest.TestCase):
    def test_every_class(self):
        self.assertEqual(r.classify("antt/third_party/x/y.rs"), "vendored")
        self.assertEqual(r.classify("rattle/tests/a.rt"), "test")
        self.assertEqual(r.classify("antt/crates/antt-lsp/src/tests.rs"), "test")
        self.assertEqual(r.classify(".github/workflows/claim.yml"), "tooling")
        # The CI automation is product: a bug in it stalls every pull request.
        self.assertEqual(r.classify(".github/workflows/antt.yml"), "production")
        self.assertEqual(r.module_of(".github/scripts/ci_queue.py"), "ci-automation")
        self.assertEqual(r.classify("antt/tools/par-tests/par_tests.py"), "tooling")
        self.assertEqual(r.classify("README.md"), "docs")
        self.assertEqual(r.classify("antt/crates/antt-lsp/src/position.rs"), "production")

    def test_a_patched_vendored_file_is_ours(self):
        with mock.patch.object(r, "PATCHED", ["antt/third_party/x/*.antt"]):
            self.assertEqual(r.classify("antt/third_party/x/a.antt"), "production")
            self.assertEqual(r.module_of("antt/third_party/x/a.antt"), "patched-vendored")
            self.assertEqual(r.classify("antt/third_party/x/a.rs"), "vendored")

    def test_modules(self):
        self.assertEqual(r.module_of("antt/crates/antt-lsp/src/position.rs"), "antt-crate-antt-lsp")
        self.assertEqual(r.module_of("rattle/compiler/x.rs"), "rattle-compiler")
        self.assertEqual(r.module_of("antt/Cargo.toml"), "build-manifests")
        self.assertEqual(r.module_of("arm64-model/A64/Exec.lean"), "arm64-model")
        self.assertEqual(r.module_of("win-model/win-user/lean/Main.lean"), "win-model")


class Covered(unittest.TestCase):
    def test_every_module_has_a_check(self):
        # A new module needs a check in CHECKS, or a line there that says why none can exist (#1373).
        self.assertEqual(r.uncovered(r.census()[2]), [])

    def test_a_module_without_a_check_is_listed(self):
        with mock.patch.object(r, "CHECKS", [c for c in r.CHECKS if "ptx-model" not in c["owners"]]):
            self.assertEqual(r.uncovered(["ptx-model", "stack"]), ["ptx-model"])
            self.assertIn("  unmapped:\n    - ptx-model\n", r.render(["ptx-model/PTXModel.lean", "stack/a.rs"]))

    def test_no_module_left_reads_as_an_empty_list(self):
        self.assertIn("  unmapped: []\n", r.render(["stack/a.rs"]))


class CheckMode(unittest.TestCase):
    def test_check_fails_on_a_stale_file_and_passes_on_a_fresh_one(self):
        with tempfile.TemporaryDirectory() as d:
            out = pathlib.Path(d) / "REDTEST-CHECKLIST.yaml"
            with mock.patch.object(r, "OUT", out), mock.patch.object(r, "render", lambda: "fresh\n"):
                out.write_text("stale\n")
                self.assertEqual(r.main(["x", "--check"]), 1)
                self.assertEqual(r.main(["x"]), 0)
                self.assertEqual(r.main(["x", "--check"]), 0)

    def test_no_check_is_pass_without_a_receipt(self):
        text = r.render()
        self.assertNotIn("status: Pass", text)
        self.assertIn("pass: 0", text)


class Stable(unittest.TestCase):
    """The committed file must not change when a pull request only adds files."""

    BASE = ["antt/crates/antt-lsp/src/position.rs", "rattle/compiler/a.rs", "rattle/tests/a.rt",
            "README.md", "antt/Cargo.toml"]

    def test_a_new_file_in_an_existing_module_changes_nothing(self):
        more = self.BASE + ["rattle/compiler/b.rs", "rattle/compiler/c/d.rs", "rattle/tests/b.rt",
                            "antt/crates/antt-lsp/src/other.rs", "docs.md"]
        self.assertEqual(r.render(sorted(self.BASE)), r.render(sorted(more)))

    def test_a_new_module_does_change_it(self):
        more = self.BASE + ["antt/crates/antt-new/src/lib.rs"]
        self.assertNotEqual(r.render(sorted(self.BASE)), r.render(sorted(more)))
        self.assertIn("  - id: antt-crate-antt-new\n", r.render(sorted(more)))

    def test_the_census_is_still_available(self):
        with mock.patch.object(r, "tracked", lambda: sorted(self.BASE)):
            text = r.inventory()
        self.assertIn("tracked_files: 5\n", text)
        self.assertIn("  - id: rattle-compiler\n    production_files: 1\n", text)
        with mock.patch.object(r, "inventory", lambda: "census\n"):
            self.assertEqual(r.main(["x", "--inventory"]), 0)

    def test_the_committed_file_holds_no_file_count(self):
        text = r.render(sorted(self.BASE))
        for word in ("tracked_files", "production_files", "files:", "rust_test_functions"):
            self.assertNotIn(word, text)


if __name__ == "__main__":
    unittest.main()
