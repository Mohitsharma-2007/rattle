"""Fail when a comment, a doc or a bot message names a script that is not there.

Reads tools/*.py, .github/scripts/*.py, .github/workflows/*.yml, AGENTS.md and
CONTRIBUTING.yaml, takes every word that looks like one of our script names
(a stem ending in .py or .sh), and fails when no tracked file has that name. A
path (tools/check.py), a glob (test_*.py), a placeholder ({name}.py) and a
GitHub expression (${{ ... }}) are not read as names. EXAMPLES holds names
that stand for an example, not for one of our scripts.

A name counts when any tracked file has that base name, wherever it is: the
same name in another area is enough. Run it from the repository root:

    python3 -B .github/scripts/test_named_scripts.py
"""
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCANNED = (".github/scripts/*.py", ".github/workflows/*.yml", "tools/*.py")
FILES = ("AGENTS.md", "CONTRIBUTING.yaml")
# A name is a word ending in .py or .sh, not part of a path, a placeholder or a longer word.
NAME = re.compile(r"(?<![\w./\\{-])([A-Za-z_][A-Za-z0-9_.-]*\.(?:py|sh))(?![\w}])")
EXPRESSION = re.compile(r"\$\{\{.*?\}\}")
# Names that stand for an example, not for one of our scripts: a fake file or
# tree in a test, a stand-in, or a file of another project. Keep this short.
EXAMPLES = frozenset({
    "a.py", "b.py", "v.py", "x.py",  # one-letter stand-ins in tests
    "conftest.py", "setup.py",  # files of a Python project, not ours
    "deploy.sh", "old.sh",  # fake files in test_no_secrets
    "desktop.py",  # a file that must not exist in the stats job
    "gate.py", "gone.py", "gone.sh", "test_gate.py",  # test_floor_docs' fake tree
})
# A name no file has, kept in two pieces so this file names no script itself.
NO_SUCH = "no-such-script"


def texts(root):
    """{relative path: text} for every scanned file of a checkout."""
    rels = [p.relative_to(root).as_posix() for pattern in SCANNED for p in sorted(root.glob(pattern))]
    rels += [rel for rel in FILES if (root / rel).is_file()]
    return {rel: (root / rel).read_text(encoding="utf-8", errors="replace") for rel in sorted(rels)}


def tracked(root=ROOT):
    """The base name of every tracked file, or None outside a git checkout.

    In a checkout a git that fails is an error, not a quiet None: a skipped
    real-tree test would look green while it checked nothing.
    """
    if not (root / ".git").exists():
        return None
    done = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True)
    return {p.rsplit("/", 1)[-1] for p in done.stdout.decode("utf-8", "surrogateescape").split("\0") if p}


def names(text):
    """(line number, name) for each script name in text."""
    for n, line in enumerate(text.splitlines(), 1):
        for m in NAME.finditer(EXPRESSION.sub("", line)):
            yield n, m.group(1)


def dangling(all_texts, known, examples=EXAMPLES):
    """[(file, line, name)] for each name that no file named in `known` has."""
    return [(rel, n, name) for rel, text in all_texts.items() for n, name in names(text)
            if name not in examples and name not in known]


def report(problems):
    """One line per missing name, with every place it is named."""
    where = {}
    for rel, n, name in problems:
        where.setdefault(name, []).append(f"{rel}:{n}")
    return "\n".join(f"{name}: no tracked file has this name, but it is named at {', '.join(places)}"
                     for name, places in sorted(where.items()))


class NamedScripts(unittest.TestCase):
    def test_the_real_tree_has_no_dangling_script_name(self):
        known = tracked()
        if known is None:
            self.skipTest("not a git checkout (a copy of .github alone is not one)")
        problems = dangling(texts(ROOT), known)
        self.assertEqual(problems, [], report(problems))

    def test_every_scanned_kind_has_a_file(self):
        for pattern in SCANNED:
            self.assertTrue(sorted(ROOT.glob(pattern)), f"nothing matches {pattern}")
        for rel in FILES:
            self.assertTrue((ROOT / rel).is_file(), f"{rel} is missing")

    def test_every_example_is_still_mentioned(self):
        all_texts = texts(ROOT)
        all_texts.pop(".github/scripts/test_named_scripts.py", None)
        mentioned = {name for text in all_texts.values() for _, name in names(text)}
        self.assertLessEqual(EXAMPLES, mentioned, "remove the examples nothing names any more")

    def test_a_name_with_no_file_fails_and_names_file_and_script(self):
        problems = dangling({f"{NO_SUCH}.py": f"See {NO_SUCH}.py.\n"}, set())
        self.assertEqual(problems, [(f"{NO_SUCH}.py", 1, f"{NO_SUCH}.py")])
        self.assertIn(f"{NO_SUCH}.py: no tracked file has this name", report(problems))
        self.assertIn(f"{NO_SUCH}.py:1", report(problems))

    def test_a_made_up_name_fails_in_the_real_tree(self):
        known = tracked()
        if known is None:
            self.skipTest("not a git checkout (a copy of .github alone is not one)")
        self.assertIn("check.py", known)
        self.assertNotIn(f"{NO_SUCH}.py", known)
        problems = dangling({"AGENTS.md": f"Run check.py, then see {NO_SUCH}.py.\n"}, known)
        self.assertEqual(problems, [("AGENTS.md", 1, f"{NO_SUCH}.py")])

    def test_a_name_with_a_file_passes(self):
        self.assertEqual(dangling({f"{NO_SUCH}.py": f"See {NO_SUCH}.py.\n"}, {f"{NO_SUCH}.py"}), [])

    def test_an_example_passes(self):
        self.assertEqual(dangling({f"{NO_SUCH}.py": "See gate.py.\n"}, set()), [])

    def test_a_path_is_not_a_name(self):
        self.assertEqual(dangling({f"{NO_SUCH}.py": f"tools/{NO_SUCH}.py ./{NO_SUCH}.sh a\\{NO_SUCH}.py\n"},
                                  set()), [])

    def test_a_glob_is_not_a_name(self):
        self.assertEqual(dangling({f"{NO_SUCH}.py": "test_*.py *.sh {name}.py\n"}, set()), [])

    def test_an_expression_is_not_a_name(self):
        self.assertEqual(dangling({f"{NO_SUCH}.py": f"${{{{ format('{NO_SUCH}.py') }}}}\n"}, set()), [])

    def test_punctuation_keeps_the_name(self):
        got = [name for _, name in names("(pr_box.py), `check.py`: run check.py.\n")]
        self.assertEqual(got, ["pr_box.py", "check.py", "check.py"])


if __name__ == "__main__":
    unittest.main()
