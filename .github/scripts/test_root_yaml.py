# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
import tempfile
import unittest
from pathlib import Path

import project_yaml
import root_yaml as R

AUDIT = """schema: audit
document: AUDIT
lanes:
- id: code
  paths: [src]
"""
TODO = """schema: todo
document: TODO
row_shapes:
  items: [id, task]
items:
- id: one
  task: The first
- id: two
  task: The second
"""


class Root(unittest.TestCase):
    def found(self, files, extra=("src/a.rs",)):
        root = Path(tempfile.mkdtemp())
        files = {"AUDIT.yaml": AUDIT, **files}
        for name, text in files.items():
            (root / name).write_text(text, encoding="utf-8")
        return R.problems(root, [*files, *extra])[0]

    def test_documents_in_shape_pass(self):
        self.assertEqual(self.found({"TODO.yaml": TODO}), [])

    def test_a_key_written_twice_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO + "document: TODO\n"}), ["TODO.yaml:10: duplicate key 'document'"])

    def test_a_document_without_its_name_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO.replace("document: TODO\n", "")}), ["TODO.yaml: has no document:"])

    def test_a_document_with_another_files_name_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO.replace("document: TODO", "document: PLAN")}),
                         ["TODO.yaml: document is 'PLAN', the file's name says 'TODO'"])

    def test_a_list_at_the_top_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": "- one\n"}), ["TODO.yaml: must be a mapping at the top level"])

    def test_a_row_without_a_field_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO.replace("  task: The second\n", "")}), ["TODO.yaml: items row two has no task"])

    def test_a_row_with_an_empty_field_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO.replace("The second", "")}), ["TODO.yaml: items row two has no task"])

    def test_a_shape_for_a_list_that_is_not_there_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO.replace("  items: [id, task]", "  rows: [id, task]")}),
                         ["TODO.yaml: row_shapes names rows, which is not a list in the file"])

    def test_an_id_used_twice_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO.replace("id: two", "id: one")}), ["TODO.yaml: the id one is twice in items"])

    def test_an_id_used_twice_with_another_between_is_refused(self):
        self.assertEqual(self.found({"TODO.yaml": TODO + "- id: one\n  task: The third\n"}), ["TODO.yaml: the id one is twice in items"])

    def test_an_id_used_twice_deep_in_a_document_is_refused(self):
        deep = "schema: x\ndocument: OPTIMIZE\nrulings:\n- id: a\n  findings:\n  - id: f\n  - id: f\n- id: b\n  findings:\n  - id: f\n"
        self.assertEqual(self.found({"OPTIMIZE.yaml": deep}), ["OPTIMIZE.yaml: the id f is twice in rulings[a].findings"])

    def test_a_folder_in_no_lane_is_refused(self):
        self.assertEqual(self.found({}, ["src/a.rs", "tools/b.py"]), ["AUDIT.yaml: the folder tools is in no lane"])

    def test_a_lane_for_a_folder_that_is_gone_is_refused(self):
        self.assertEqual(self.found({}, []), ["AUDIT.yaml: a lane names src, which is not in the repository"])


class Reader(unittest.TestCase):
    """What the root documents use and the templates do not."""

    def load(self, text):
        return project_yaml.checker().load(text)

    def test_quoted_text_over_several_lines_is_one_value(self):
        self.assertEqual(self.load("a: 'one # not a comment\n\n  it''s two: three'  # a comment\nb: 1\n"),
                         {"a": "one # not a comment  it's two: three", "b": "1"})

    def test_a_list_row_goes_on_below(self):
        self.assertEqual(self.load("- one\n  two\n- 'three\n  - four'\n"), ["one two", "three - four"])

    def test_double_quotes_read_escapes(self):
        self.assertEqual(self.load(r'a: "say \"x\" # \\ \x41 \u00e9"  # why'), {"a": 'say "x" # \\ A é'})

    def test_a_line_in_double_quotes_that_ends_in_a_backslash_joins_the_next(self):
        self.assertEqual(self.load('a: "one\\\n  \\ two"\n'), {"a": "one two"})

    def test_an_apostrophe_in_plain_text_opens_no_quote(self):
        self.assertEqual(self.load("a: it's here  # a comment\nb: [don't, 'x, y']\n"), {"a": "it's here", "b": ["don't", "x, y"]})

    def test_block_text_keeps_its_hashes_and_quotes(self):
        self.assertEqual(self.load("a: >-\n  Fixes #1 and # 2,\n\n  'open\nb: 1\n"), {"a": "Fixes #1 and # 2, 'open", "b": "1"})

    def test_a_quote_that_never_closes_is_refused(self):
        with self.assertRaisesRegex(Exception, ":1: a quote opens here and never closes"):
            self.load("a: 'one\nb: two\n")

    def test_an_unknown_escape_is_refused_with_its_line(self):
        with self.assertRaisesRegex(Exception, ":2: an escape this reader does not know"):
            self.load('a: 1\nb: "\\q"\n')

    def test_a_key_written_twice_between_braces_is_refused(self):
        with self.assertRaisesRegex(Exception, ":2: duplicate key 'id'"):
            self.load("rows:\n- {id: one, id: two, task: ok}\n")

    def test_block_text_in_a_list_row_ends_at_the_next_key(self):
        self.assertEqual(self.load("- task: |\n    example\n  id: one # comment\n- id: one\n- |\n  plain: text\n- last\n"),
                         [{"task": "example", "id": "one"}, {"id": "one"}, "plain: text", "last"])

    def test_brackets_that_do_not_match_are_refused(self):
        for value in ("[unfinished", "{a: 1", "[a, {b: 1]", "[a]]", "[a] b"):
            with self.subTest(value), self.assertRaisesRegex(Exception, ":2: the brackets of .* do not match"):
                self.load("a: 1\ntask: " + value + "\n")

    def test_brackets_inside_quotes_or_within_each_other_are_read(self):
        self.assertEqual(self.load("a: [b, {c: '}'}, [']']]\n"), {"a": ["b", {"c": "}"}, ["]"]]})


if __name__ == "__main__":
    unittest.main()
