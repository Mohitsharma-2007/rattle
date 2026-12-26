"""Tests for mistakes.py: each kind of broken MISTAKES.yaml is refused."""
import subprocess
import tempfile
import unittest
from pathlib import Path

import mistakes

GOOD = """schema: mistakes
enforcement:
  slow-thing:
  - gate:tools/guard.sh
  - test:tests/t.py::test_fast
lessons:
  slow-thing:
    cause: it was slow
    prevention: keep it fast
    guards: [tools/guard.sh]
"""


class Repo:
    def __init__(self, text=GOOD):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "tools").mkdir()
        (self.root / "tools/guard.sh").write_text("#!/bin/sh\n")
        (self.root / "tests").mkdir()
        (self.root / "tests/t.py").write_text("def test_fast(): pass\n")
        (self.root / "MISTAKES.yaml").write_text(text)
        g = ["git", "-C", str(self.root)]
        subprocess.run(g + ["init", "-q"], check=True)
        subprocess.run(g + ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q",
                            "--allow-empty", "-m", "base"], check=True)

    def commit(self, msg):
        subprocess.run(["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@t",
                        "commit", "-q", "--allow-empty", "-m", msg], check=True)

    def check(self, rng=None, stubs=False):
        return mistakes.check(self.root, rng, stubs)


class MistakesTest(unittest.TestCase):
    def test_a_good_file_passes(self):
        self.assertEqual(Repo().check(), [])

    def test_a_lesson_without_enforcement_fails(self):
        r = Repo(GOOD.replace("enforcement:\n  slow-thing:\n  - gate:tools/guard.sh\n  - test:tests/t.py::test_fast\n", "enforcement:\n"))
        self.assertIn("slow-thing: a lesson with no enforcement refs, so nothing stops it coming back", r.check())

    def test_enforcement_without_a_lesson_fails(self):
        r = Repo(GOOD.replace("lessons:\n", "lessons:\n  other:\n    cause: x\n    prevention: y\n").replace(
            "enforcement:\n", "enforcement:\n  ghost:\n  - gate:tools/guard.sh\n"))
        p = r.check()
        self.assertIn("ghost: in enforcement but has no lesson", p)
        self.assertIn("other: a lesson with no enforcement refs, so nothing stops it coming back", p)

    def test_a_guard_that_does_not_exist_fails(self):
        r = Repo(GOOD.replace("gate:tools/guard.sh", "gate:tools/gone.sh"))
        self.assertIn("slow-thing: gate:tools/gone.sh: no such file", r.check())

    def test_a_test_ref_whose_name_is_absent_fails(self):
        r = Repo(GOOD.replace("::test_fast", "::test_renamed"))
        self.assertIn("slow-thing: test:tests/t.py::test_renamed: tests/t.py has no test_renamed", r.check())

    def test_a_workflow_ref_names_a_step_or_a_job_that_is_there(self):
        workflow = ("name: ci\non: push\njobs:\n  build:\n    name: the build\n    steps:\n"
                    "      # name: Lint\n      - name: \"Links: all\"\n      - uses: x\n        name: Test\n")

        def problems(ref):
            r = Repo(GOOD.replace("gate:tools/guard.sh", ref))
            (r.root / "w.yml").write_text(workflow)
            return [p for p in r.check() if "workflow:" in p]
        for name in ("the build", "Test"):
            self.assertEqual(problems(f"workflow:w.yml::{name}"), [], name)
        self.assertEqual(problems("'workflow:w.yml::Links: all'"), [])
        # The step was deleted or renamed, or the ref names only the file: the lesson has no guard.
        for ref in ("workflow:w.yml::Lint", "workflow:w.yml::ci", "workflow:w.yml", "workflow:gone.yml::Test"):
            self.assertEqual(len(problems(ref)), 1, ref)

    def test_an_empty_cause_fails(self):
        r = Repo(GOOD.replace("    cause: it was slow\n", ""))
        self.assertIn("slow-thing: cause is missing", r.check())

    def test_a_cited_key_without_a_lesson_fails(self):
        r = Repo()
        r.commit("fix\n\nMistake: new-thing")
        self.assertEqual(r.check("HEAD~1..HEAD"),
                         ["Mistake: new-thing is cited by a commit but MISTAKES.yaml has no lesson (run with --add-stubs)"])

    def test_a_cited_known_key_passes(self):
        r = Repo()
        r.commit("fix\n\nMistake: slow-thing")
        self.assertEqual(r.check("HEAD~1..HEAD"), [])

    def test_a_commit_without_a_trailer_passes(self):
        r = Repo()
        r.commit("an outside contributor's fix")
        self.assertEqual(r.check("HEAD~1..HEAD"), [])

    def test_add_stubs_writes_a_todo_lesson_that_still_fails(self):
        r = Repo()
        r.commit("fix\n\nMistake: new-thing")
        p = r.check("HEAD~1..HEAD", stubs=True)
        enforcement, lessons = mistakes.parse((r.root / "MISTAKES.yaml").read_text())
        self.assertEqual(enforcement["new-thing"], ["TODO"])
        self.assertEqual(lessons["new-thing"]["cause"], "TODO")
        self.assertEqual(enforcement["slow-thing"], ["gate:tools/guard.sh", "test:tests/t.py::test_fast"])
        self.assertIn("new-thing: cause is still TODO", p)
        self.assertIn("new-thing: enforcement ref is still TODO", p)

    def test_add_stubs_fills_an_empty_template(self):
        r = Repo("schema: mistakes\nenforcement: {}\nlessons: {}\n")
        r.commit("fix\n\nMistake: first-one")
        r.check("HEAD~1..HEAD", stubs=True)
        enforcement, lessons = mistakes.parse((r.root / "MISTAKES.yaml").read_text())
        self.assertEqual(list(enforcement), ["first-one"])
        self.assertEqual(list(lessons), ["first-one"])


def lesson(key, cause="c"):
    return (f"  {key}:\n  - gate:tools/guard.sh\n",
            f"  {key}:\n    cause: {cause}\n    prevention: p\n    guards: [g]\n")


def text_of(*keys, **causes):
    pairs = [lesson(k, causes.get(k.replace("-", "_"), "c")) for k in keys]
    return ("schema: mistakes\nenforcement:\n" + "".join(e for e, _ in pairs)
            + "lessons:\n" + "".join(l for _, l in pairs))


class OrderTest(unittest.TestCase):
    def test_keys_out_of_order_are_refused(self):
        p = Repo(text_of("b-thing", "a-thing")).check()
        self.assertTrue(any(x.startswith("a-thing: comes after b-thing in enforcement") for x in p), p)
        self.assertTrue(any(x.startswith("a-thing: comes after b-thing in lessons") for x in p), p)
        self.assertEqual(Repo(text_of("a-thing", "b-thing")).check(), [])

    def test_a_key_written_twice_is_refused(self):
        p = Repo(text_of("a-thing", "a-thing")).check()
        self.assertIn("a-thing: written twice in enforcement", p)
        self.assertIn("a-thing: written twice in lessons", p)

    def test_sort_moves_whole_lessons_and_changes_no_line(self):
        before = text_of("c-thing", "a-thing", "b-thing")
        after = mistakes.sorted_text(before)
        self.assertEqual(after, text_of("a-thing", "b-thing", "c-thing"))
        self.assertEqual(sorted(before.splitlines()), sorted(after.splitlines()))
        self.assertEqual(mistakes.sorted_text(after), after)

    def test_add_stubs_puts_the_stub_at_its_place_in_order(self):
        r = Repo(text_of("a-thing", "z-thing"))
        r.commit("fix\n\nMistake: m-thing")
        r.check("HEAD~1..HEAD", stubs=True)
        enforcement, lessons = mistakes.parse((r.root / "MISTAKES.yaml").read_text())
        self.assertEqual(list(enforcement), ["a-thing", "m-thing", "z-thing"])
        self.assertEqual(list(lessons), ["a-thing", "m-thing", "z-thing"])

    def test_text_another_yaml_reader_refuses_is_named(self):
        for value, why in (("it broke: twice", "a colon followed by a space"),
                           ("seen in PR #12", "a # after a space"),
                           ("`x` was gone", "starts with `"),
                           ("'it''s", "quotes do not close")):
            with self.subTest(value=value):
                text = GOOD.replace("cause: it was slow", f"cause: {value}")
                self.assertTrue(any(why in p and p.startswith("line 8:") for p in Repo(text).check()))

    def test_quoted_text_is_read_as_it_was_meant(self):
        text = GOOD.replace("cause: it was slow", "cause: 'it''s slow: see #12'")
        self.assertEqual(Repo(text).check(), [])
        self.assertEqual(mistakes.parse(text)[1]["slow-thing"]["cause"], "it's slow: see #12")

    def test_the_real_file_is_plain_yaml(self):
        real = (Path(__file__).resolve().parents[2] / "MISTAKES.yaml").read_text(encoding="utf-8")
        self.assertEqual(mistakes.yaml_problems(real), [])

    def test_the_real_file_is_in_order(self):
        real = Path(__file__).resolve().parents[2] / "MISTAKES.yaml"
        self.assertEqual(mistakes.order_problems(real.read_text(encoding="utf-8")), [])


class MergeTest(unittest.TestCase):
    def test_both_sides_lessons_are_kept(self):
        base = text_of("b-thing")
        merged = mistakes.merge3(base, text_of("a-thing", "b-thing"), text_of("b-thing", "c-thing"))
        self.assertEqual(merged, text_of("a-thing", "b-thing", "c-thing"))

    def test_a_lesson_one_side_changed_or_removed_follows_that_side(self):
        base = text_of("a-thing", "b-thing")
        merged = mistakes.merge3(base, text_of("a-thing", "b-thing", a_thing="better"), text_of("a-thing"))
        self.assertEqual(merged, text_of("a-thing", a_thing="better"))

    def test_one_lesson_changed_two_ways_stops(self):
        base = text_of("a-thing")
        with self.assertRaisesRegex(ValueError, "a-thing"):
            mistakes.merge3(base, text_of("a-thing", a_thing="x"), text_of("a-thing", a_thing="y"))

    def test_two_branches_that_each_add_a_lesson_merge_without_a_conflict(self):
        """The reason for the order: git itself merges them."""
        r = Repo(text_of("b-thing", "m-thing", "y-thing"))
        g = ["git", "-C", str(r.root), "-c", "user.name=t", "-c", "user.email=t@t"]

        def branch(name, keys):
            subprocess.run(g + ["checkout", "-q", "-b", name, "base"], check=True)
            (r.root / "MISTAKES.yaml").write_text(text_of(*keys))
            subprocess.run(g + ["commit", "-q", "-am", name], check=True)

        subprocess.run(g + ["add", "-A"], check=True)
        subprocess.run(g + ["commit", "-q", "-m", "files"], check=True)
        subprocess.run(g + ["branch", "base"], check=True)
        branch("one", ["b-thing", "d-thing", "m-thing", "y-thing"])
        branch("two", ["b-thing", "m-thing", "s-thing", "y-thing"])
        done = subprocess.run(g + ["merge", "-q", "--no-edit", "one"], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual(r.check(), [])

    def test_resolve_settles_a_real_conflict(self):
        """Old branches added at the end of each map; they conflict, and --resolve keeps both."""
        r = Repo(text_of("b-thing"))
        g = ["git", "-C", str(r.root), "-c", "user.name=t", "-c", "user.email=t@t"]
        subprocess.run(g + ["add", "-A"], check=True)
        subprocess.run(g + ["commit", "-q", "-m", "files"], check=True)
        subprocess.run(g + ["branch", "base"], check=True)
        for name, keys in (("one", ["b-thing", "z-thing"]), ("two", ["b-thing", "c-thing"])):
            subprocess.run(g + ["checkout", "-q", "-b", name, "base"], check=True)
            (r.root / "MISTAKES.yaml").write_text(text_of(*keys))
            subprocess.run(g + ["commit", "-q", "-am", name], check=True)
        done = subprocess.run(g + ["merge", "-q", "--no-edit", "one"], capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual(mistakes.main(["--resolve", "--root", str(r.root)]), 0)
        self.assertEqual((r.root / "MISTAKES.yaml").read_text(), text_of("b-thing", "c-thing", "z-thing"))
        self.assertEqual(r.check(), [])


if __name__ == "__main__":
    unittest.main()
