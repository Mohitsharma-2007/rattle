"""Tests for md_links.py."""
import unittest

import md_links as M


def bad(text, rel="ROADMAP.yaml"):
    return [t for _, t in M.broken(rel, text)]


class Links(unittest.TestCase):
    def test_existing_files_and_anchors_pass(self):
        self.assertEqual(bad("[a](CONTRIBUTING.yaml) [b](rattle/docs/THREAT_MODEL.md#the-machine) [c](/README.md)"), [])

    def test_an_anchor_that_is_no_heading_is_broken(self):
        self.assertEqual(bad("[a](rattle/docs/THREAT_MODEL.md#no-such-heading) [b](README.md#open-questions)"),
                         ["rattle/docs/THREAT_MODEL.md#no-such-heading"])

    def test_anchors_are_named_as_github_names_them(self):
        text = "# One, two: `three`\n## [Linked](x.md) title\n## Twice\n## Twice\n```\n# not a heading\n```\n<a id=\"by-hand\"></a>\n"
        self.assertEqual(M.anchors(text), {"one-two-three", "linked-title", "twice", "twice-1", "by-hand"})

    def test_the_root_yaml_documents_are_checked(self):
        files = M.tracked_markdown()
        self.assertIn("CONTRIBUTING.yaml", files)
        self.assertIn("ROADMAP.yaml", files)
        self.assertNotIn(".github/automerge.yaml", files)

    def test_relative_to_the_file(self):
        self.assertEqual(bad("[t](THREAT_MODEL.md)", "rattle/docs/x.md"), [])
        self.assertEqual(bad("[t](THREAT_MODEL.md)"), ["THREAT_MODEL.md"])

    def test_web_mail_anchor_and_code_are_skipped(self):
        text = "[w](https://x.invalid/none.md) [m](mailto:a@b.invalid) [h](#top) `[c](nope.md)`\n```\n[f](nope.md)\n```\n"
        self.assertEqual(bad(text), [])

    def test_only_a_matching_fence_closes_code(self):
        text = (
            "````markdown\n"
            "```\n[short](short.md)\n"
            "~~~\n[mixed](mixed.md)\n"
            "````python\n[info](info.md)\n"
            "`````  \n[outside](outside.md)\n"
        )
        self.assertEqual(list(M.broken("ROADMAP.yaml", text)), [(9, "outside.md")])

    def test_tilde_fences_and_unclosed_fences(self):
        text = "~~~~text\n~~~\n[short](short.md)\n~~~~\n[outside](outside.md)"
        self.assertEqual(bad(text), ["outside.md"])
        self.assertEqual(bad("~~~text\n[inside](inside.md)"), [])

    def test_inline_backticks_do_not_open_a_fence(self):
        self.assertEqual(bad("```literal``` [outside](outside.md)"), ["outside.md"])

    def test_titles_and_angle_brackets(self):
        self.assertEqual(bad('[a](nope.md "title") [b](<gone.md>)'), ["nope.md", "gone.md"])

    def test_the_tree_has_no_broken_links(self):
        self.assertEqual(M.main([]), 0)


if __name__ == "__main__":
    unittest.main()
