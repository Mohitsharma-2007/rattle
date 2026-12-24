# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
import shutil
import tempfile
import unittest
from pathlib import Path

import project_yaml as Y

C = Y.checker()


class Templates(unittest.TestCase):
    def test_the_repository_is_in_step(self):
        self.assertEqual(Y.main(["--check"]), 0)

    def test_there_are_at_least_fifty_templates_each_with_a_sample(self):
        names = sorted(p.name for p in Y.TEMPLATES.glob("*.yaml"))
        self.assertGreaterEqual(len(names), 50)
        self.assertEqual(names, sorted(p.name for p in Y.SAMPLES.glob("*.yaml")))

    def test_every_template_names_its_check(self):
        for path in Y.TEMPLATES.glob("*.yaml"):
            doc = C.load(path.read_text(encoding="utf-8"), path.name)
            self.assertTrue(doc.get("enforced_by"), path.name)
            self.assertEqual(doc.get("document"), path.stem, path.name)

    def test_a_template_change_makes_antts_copy_stale(self):
        templates, crate = Path(tempfile.mkdtemp()), Path(tempfile.mkdtemp())
        for p in Y.TEMPLATES.glob("*.yaml"):
            shutil.copy(p, templates)
            shutil.copy(p, crate)
        todo = templates / "TODO.yaml"
        todo.write_text(todo.read_text() + "# one more line\n")
        self.assertNotEqual(Y.synced(templates, crate), [])
        Y.write(templates, crate)
        self.assertEqual(Y.synced(templates, crate), [])

    def test_a_missing_copy_says_so(self):
        templates = Path(tempfile.mkdtemp())
        shutil.copy(Y.TEMPLATES / "TODO.yaml", templates)
        crate = Path(tempfile.mkdtemp()) / "none"
        self.assertEqual(Y.synced(templates, crate), [f"antt's copy is missing at {crate}"])

    def test_a_file_in_antts_copy_that_is_no_template_is_reported(self):
        templates, crate = Path(tempfile.mkdtemp()), Path(tempfile.mkdtemp())
        shutil.copy(Y.TEMPLATES / "TODO.yaml", templates)
        shutil.copy(Y.TEMPLATES / "TODO.yaml", crate)
        (crate / "EXTRA.yaml").write_text("schema: extra\n")
        self.assertEqual(Y.synced(templates, crate), ["EXTRA.yaml: in antt's copy, not a template"])


class Checker(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        for p in Y.SAMPLES.iterdir():
            shutil.copy(p, self.root)

    def test_the_samples_pass(self):
        self.assertEqual(C.problems(Y.TEMPLATES, self.root), [])

    def test_a_missing_file_fails(self):
        (self.root / "DECISIONS.yaml").unlink()
        problems = C.problems(Y.TEMPLATES, self.root)
        self.assertTrue(any(p.startswith("DECISIONS.yaml: missing") for p in problems), problems)

    def test_a_row_without_a_required_field_fails(self):
        p = self.root / "DECISIONS.yaml"
        p.write_text(p.read_text().replace("    why: Backups and diffs stay simple\n", ""))
        self.assertEqual(C.problems(Y.TEMPLATES, self.root), ["DECISIONS.yaml: decisions row notes-as-files has no 'why'"])

    def test_a_wrong_schema_fails(self):
        p = self.root / "TODO.yaml"
        p.write_text(p.read_text().replace("schema: todo\n", "schema: tasks\n"))
        self.assertEqual(C.problems(Y.TEMPLATES, self.root), ["TODO.yaml: schema is 'tasks', the template's is 'todo'"])

    def test_a_dropped_top_level_key_fails(self):
        p = self.root / "CHANGELOG.yaml"
        p.write_text(p.read_text().replace("enforced_by:", "enforced:"))
        self.assertIn("CHANGELOG.yaml: the top-level key 'enforced_by' is missing", C.problems(Y.TEMPLATES, self.root))

    def test_an_unlisted_root_document_fails(self):
        (self.root / "EXTRA.yaml").write_text("schema: extra\n")
        self.assertEqual(C.problems(Y.TEMPLATES, self.root),
                         ["DOCUMENTATION.yaml: the root document EXTRA.yaml is not under body.ownership"])

    def test_a_line_outside_the_subset_is_reported_not_guessed(self):
        with self.assertRaises(C.Unreadable):
            C.load("a: 1\n  b: 2\n")


if __name__ == "__main__":
    unittest.main()
