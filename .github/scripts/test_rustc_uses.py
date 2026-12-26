# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Tests of rustc_uses.py. The names of the two programs are put together, so that no line here is a call."""
import json
import unittest
import unittest.mock
from pathlib import Path

import rattle_compiler
import rustc_uses as U

ROOT = Path(__file__).resolve().parents[2]

R, C = "rustc", "cargo"


def count(path, *lines):
    return len(U.calls(path, "\n".join(lines) + "\n"))


class Calls(unittest.TestCase):
    def test_a_call_is_found_in_each_kind_of_file(self):
        for path, line in (("stack/test.sh", f'  {R} "$' + '{flags[@]}" --test src/lib.rs'),
                           ("stack/test.sh", f"{C} build --release"),
                           ("stack/test.sh", f"{C} +nightly test"),
                           ("rattle/tests/x.sh", "$" + "{RUSTC:-" + R + "}"),
                           ("stack/test.ps1", "{ " + R + " @flags --test }"),
                           (".github/workflows/x.yml", f"        run: {R} --version"),
                           ("stack/x/test.py", f'subprocess.run(["{R}", "--edition", "2024"])'),
                           ("stack/x/test.py", f'    "{R}", "--edition", "2024",'),
                           ("stack/x/test.py", f'say("{R}", "--edition")'),
                           ("stack/x/test.py", f'subprocess.run("{C} build", shell=True)'),
                           ("stack/x/src/tests.rs", f'let c = Command::new("{R}")'),
                           ("stack/x/src/main.rt", f'let c = Command::new("{C}")')):
            self.assertEqual(count(path, line), 1, (path, line))

    def test_a_script_without_an_ending_is_read_by_its_first_line(self):
        self.assertEqual(count("stack/tool", "#!/usr/bin/env python3", f'run(["{R}", "-O"])'), 1)
        self.assertEqual(count("stack/tool", "#!/bin/sh", f"{R} -O a.rs"), 1)
        self.assertEqual(count("stack/LICENSE", "text", f"{R} -O a.rs"), 0)

    def test_what_starts_no_program_is_no_call(self):
        for path, line in (("stack/test.sh", f"# {R} --test builds it"),
                           ("stack/test.sh", f"true  # {R} --test builds it"),
                           ("stack/test.sh", f"{C} rattle build"),
                           ("stack/test.sh", f"stack/{C}-rattle/{C}-rattle build"),
                           ("stack/test.sh", f'say "the {R} that builds the checker"'),
                           (".github/workflows/x.yml", f"      - name: {C} test (Windows)"),
                           ("stack/x/test.py", f'job("{C} test (Windows x86-64)", 10)'),
                           ("stack/x/test.py", f'found = shutil.which("{R}")'),
                           ("stack/x/test.py", f'RESERVED = ["antt", "{C}", "rattle"]'),
                           ("stack/x/src/tests.rs", f'finding(&findings, "{R}")'),
                           ("stack/README.md", f"{R} --version")):
            self.assertEqual(count(path, line), 0, (path, line))

    def test_antt_is_exempt_and_nothing_else(self):
        for path in ("antt/build.sh", "rattle/bootstrap.sh", "rattle/bootstrap/stage1.sh"):
            self.assertEqual(count(path, f"{R} -O a.rs", f"{C} build"), 0, path)
        for path in ("antt.sh", "stack/antt/build.sh", "rattle/tests/run.sh", "tools/build.sh"):
            self.assertEqual(count(path, f"{R} -O a.rs", f"{C} build"), 2, path)
        self.assertEqual(count("tools/build.sh", f"{C} build -p antt", f"cd antt && {C} build"), 0)
        self.assertEqual(count("tools/build.sh", f"{R} -O antt.rs", f"{C} build -p antthill"), 2)


class Change(unittest.TestCase):
    def test_a_new_rustc_call_fails(self):
        found = U.problems({"made-up/a.sh": ["1"], "made-up/b.sh": ["1"]}, {"made-up/a.sh": ["1", "2"], "made-up/b.sh": ["1"]})
        self.assertEqual([p.split(":")[0] for p in found], ["more"])
        self.assertEqual([p.split(":")[0] for p in U.problems({"made-up/a.sh": ["1"]}, {"made-up/a.sh": ["1"], "made-up/new.sh": ["1"]})], ["more"])

    def test_a_removed_call_cannot_return(self):
        found = U.problems({"made-up/a.sh": [], "made-up/b.sh": ["1", "2"]}, {"made-up/a.sh": ["1"], "made-up/b.sh": []})
        self.assertEqual([p.split(":")[0] for p in found], ["returned"])

    def test_fewer_the_same_and_a_moved_call_pass(self):
        old = {"made-up/a.sh": ["1", "2"], "made-up/b.sh": ["1"]}
        for new in (old, {"made-up/a.sh": ["1"], "made-up/b.sh": []}, {}, {"made-up/moved.sh": ["1", "2"], "made-up/b.sh": ["1"]}):
            self.assertEqual(U.problems(old, new), [], new)


def a_place(*files, **more):
    return {"name": "a place", "files": list(files), "runs": "a job", "blocked_by": "something", "removed_by": "something else", **more}


LISTS = 'KNOWN_LIBRARY=(\n  "lsp|why"\n)\nKNOWN_TEST_FAILS=(\n  "a::b|why"\n  "c::d|why"\n)\nlisted() {\n  "$1"\n}\n'
LEAVES = {"lists": "stack/rattle.sh", "target": "linux", "green_commits": 10}


class Places(unittest.TestCase):
    def test_the_list_is_written_one_way(self):
        self.assertEqual((ROOT / U.PLACES).read_text(encoding="utf-8"), json.dumps(json.loads((ROOT / U.PLACES).read_text(encoding="utf-8")), indent=2) + "\n")

    def test_a_file_that_calls_rustc_has_a_row(self):
        self.assertEqual(U.place_problems({"made-up/a.sh": ["1"], "made-up/b.sh": ["1"], "made-up/c.sh": []}, [a_place("made-up/a.sh")]),
                         [f"places: made-up/b.sh calls rustc or cargo, and no row of {U.PLACES} says where it runs and what removes it"])

    def test_a_file_with_no_call_left_leaves_the_list(self):
        self.assertEqual(U.place_problems({"made-up/a.sh": ["1"], "made-up/b.sh": []}, [a_place("made-up/a.sh", "made-up/b.sh", "gone.sh")]), [
            "places: made-up/b.sh has no call of rustc or cargo left, so it leaves `a place`",
            "places: gone.sh has no call of rustc or cargo left, so it leaves `a place`"])

    def test_a_row_says_where_it_runs_what_blocks_it_and_what_removes_it(self):
        for key in ("runs", "blocked_by", "removed_by"):
            self.assertEqual(U.place_problems({"made-up/a.sh": ["1"]}, [a_place("made-up/a.sh", **{key: ""})]), [f"places: `a place` does not say `{key}`"])
        self.assertEqual(U.place_problems({"made-up/a.sh": ["1"]}, [a_place("made-up/a.sh"), a_place("made-up/a.sh")]), ["places: made-up/a.sh is in two rows"])

    def left(self, new, lists=LISTS, passed=10, old_places=None, new_places=None):
        self.asked = []

        def record(target, enough):
            self.asked.append((target, enough))
            return passed
        old_places = [a_place("stack/test.sh", "made-up/other.sh", leaves_after=LEAVES)] if old_places is None else old_places
        return U.left_problems({"stack/test.sh": ["1", "2"], "made-up/other.sh": ["1"]}, new, old_places,
                               old_places if new_places is None else new_places, lambda path: lists, record)

    def test_the_known_failures_are_counted(self):
        self.assertEqual(U.known(LISTS), 3)
        self.assertEqual(U.known("KNOWN_LIBRARY=(\n)\n"), 0)
        self.assertGreater(U.known((ROOT / "stack/rattle.sh").read_text(encoding="utf-8")), 30)

    def test_rustc_leaves_the_stack_only_when_nothing_is_listed_as_failing_under_rattle(self):
        self.assertEqual(self.left({"stack/test.sh": [], "made-up/other.sh": ["1"]}),
                         ["left: stack/test.sh stops calling rustc, and stack/rattle.sh still lists 3 known failures under Rattle"])

    def test_rustc_leaves_the_stack_only_after_ten_green_commits_of_the_rattle_job(self):
        self.assertEqual(self.left({"made-up/other.sh": ["1"]}, lists="KNOWN_LIBRARY=(\n)\n", passed=9),
                         ["left: stack/test.sh stops calling rustc, and the Rattle job of linux has passed on 9 commits of main in a row, not 10"])
        self.assertEqual(self.asked, [("linux", 10)])
        self.assertEqual(self.left({"made-up/other.sh": ["1"]}, lists="KNOWN_LIBRARY=(\n)\n", passed=10), [])

    def test_a_call_fewer_in_a_file_that_keeps_one_asks_for_no_proof(self):
        self.assertEqual(self.left({"stack/test.sh": ["1"], "made-up/other.sh": ["1"]}), [])
        self.assertEqual(self.asked, [])
        self.assertEqual(self.left({"stack/test.sh": [], "made-up/other.sh": []}, old_places=[a_place("stack/test.sh", "made-up/other.sh")]), [])

    def test_the_list_only_gets_shorter(self):
        old = [a_place("stack/test.sh")]
        self.assertEqual(self.left({}, old_places=old, new_places=[a_place("stack/test.sh", "made-up/new.sh")]),
                         ["places: the list names 2 files, and 1 before: it only gets shorter"])
        self.assertEqual(self.left({}, old_places=old, new_places=[a_place("made-up/moved.sh")]), [])
        self.assertEqual(self.left({}, old_places=[], new_places=[a_place("made-up/a.sh", "made-up/b.sh")]), [])

    def test_the_proof_names_a_row_and_a_script_that_exist(self):
        places = json.loads((ROOT / U.PLACES).read_text(encoding="utf-8"))["places"]
        rules = [place["leaves_after"] for place in places if "leaves_after" in place]
        self.assertTrue(any("stack/test.sh" in place["files"] and "leaves_after" in place for place in places))
        targets = [row["name"] for row in rattle_compiler.load()["targets"]]
        for rule in rules:
            self.assertIn(rule["target"], targets)
            self.assertGreaterEqual(rule["green_commits"], 10)
            self.assertGreater(U.known((ROOT / rule["lists"]).read_text(encoding="utf-8")), 0)

    def test_one_git_reads_every_file_of_a_commit(self):
        files = {"made-up/a.sh": "two words  # \u00fcber\n", "made-up/empty.sh": "", "made-up/b.sh": "two\nlines"}
        said = b"".join(b"%040d blob %d\n%s\n" % (n, len(t.encode()), t.encode()) for n, t in enumerate(files.values()))
        with unittest.mock.patch.object(U, "git_bytes", return_value=said) as git:
            self.assertEqual(dict(U.texts("HEAD", list(files))), files)
        git.assert_called_once_with("cat-file", "--batch", said="".join(f"HEAD:{path}\n" for path in files).encode())

    def test_the_check_may_ask_github_for_the_record(self):
        text = (ROOT / ".github/workflows/antt.yml").read_text(encoding="utf-8")
        step = text.split("      - name: The quick checks of the whole tree (tree_checks.py)\n")[1].split("      - name:")[0]
        self.assertIn("          GH_TOKEN: ${{ github.token }}", step)
        self.assertIn("      actions: read   # rustc_uses.py asks how often the Rattle job passed on main\n", text.split("\n  repo:\n")[1].split("steps:")[0])


if __name__ == "__main__":
    unittest.main()
