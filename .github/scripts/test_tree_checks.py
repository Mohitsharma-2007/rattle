"""tree_checks.py: one list of the quick checks, run on this tree or on the one that a merge would make."""
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import tree_checks as T
import trusted_base
from test_ci_queue import jobs, workflow_texts

STEP = "workflow:.github/workflows/antt.yml::The quick checks of the whole tree (tree_checks.py)"


def programs():
    return {w for c in T.CHECKS for w in c.cmd if w.endswith((".py", ".sh"))}


class OneList(unittest.TestCase):
    def test_every_program_of_the_list_is_there(self):
        self.assertEqual([p for p in programs() if not (T.ROOT / p).is_file()], [])

    def test_every_file_a_check_runs_has_an_owner(self):
        text = (T.ROOT / ".github" / "CODEOWNERS").read_text(encoding="utf-8")
        run = {p for p in programs() | set(T.CODE) if p.endswith((".py", ".sh"))}
        self.assertEqual(sorted(p for p in run if not trusted_base.owners(p, text)), [])

    def test_the_callers_run_the_list_and_keep_none_of_their_own(self):
        own = programs()
        # What a caller runs for another reason: the bot and the landing regenerate this file.
        own.remove(".github/scripts/redtest_checklist.py")
        repo = jobs(workflow_texts()["antt.yml"])["repo"]
        self.assertIn("run: python3 -B .github/scripts/tree_checks.py --all --base \"$BASE\" --upstream refs/upstream/main\n", repo)
        self.assertIn("PR_BODY: ${{ github.event.pull_request.body }}", repo)
        land = (T.ROOT / "tools/maintainer/land-pr.sh").read_text(encoding="utf-8")
        # Keeping both sides of a conflict in two of the lists is no check.
        land = land.replace("fork_changes.py --tidy", "").replace("mistakes.py --resolve", "")
        bot = (T.ROOT / ".github/scripts/automerge_bot.py").read_text(encoding="utf-8")
        check = (T.ROOT / "tools/check.py").read_text(encoding="utf-8")
        for name, text in (("antt.yml", repo), ("land-pr.sh", land), ("automerge_bot.py", bot), ("check.py", check)):
            self.assertIn("tree_checks", text, name)
            self.assertEqual([p for p in own if f"scripts/{Path(p).name}" in text or f'"{Path(p).name}"' in text], [], name)

    def held(self, document):
        """How many rules of the document name the step; each needs its program in the list."""
        found = 0
        text = (T.ROOT / document).read_text(encoding="utf-8")
        for key, refs in re.findall(r"(?m)^  ([\w-]+):\n((?:  - .+\n)+)", text):
            if STEP in refs and key != "workflow-lint-only-in-ci":  # actionlint is a program from elsewhere
                found += 1
                named = set(re.findall(r"(?:gate|lint):(\S+)", refs)) | {
                    t.replace("/test_", "/") for t in re.findall(r"test:(\S+?)::", refs)}
                self.assertTrue(named & programs(), f"{document}: {key}")
        return found

    def test_a_lesson_that_names_the_step_has_its_program_in_the_list(self):
        self.assertGreater(self.held("MISTAKES.yaml"), 5)
        self.assertIn("actionlint", [c.cmd[0] for c in T.CHECKS])

    def test_a_rule_that_names_the_step_has_its_program_in_the_list(self):
        self.assertGreater(sum(map(self.held, ("ARCHITECTURE.yaml", "CICD.yaml", "LINT-RULES.yaml"))), 4)


class Run(unittest.TestCase):
    def go(self, *checks, **kw):
        said = []
        return T.run(checks, T.ROOT, say=said.append, **kw), said

    def test_every_failure_is_said_and_a_warning_fails_nothing(self):
        bad = (*T.PY, "-c", "import sys; print('line 3 is wrong'); sys.exit(1)")
        failed, said = self.go(T.Check("a", bad), T.Check("b", (*T.PY, "-c", "")), T.Check("c", bad),
                               T.Check("d", bad, warns=True))
        self.assertEqual(failed, ["a", "c"])
        self.assertEqual(said[0], "FAILED   a\nline 3 is wrong")
        self.assertTrue(said[1].startswith("ok       b"))
        self.assertTrue(said[3].startswith("::warning::d "))

    def test_a_check_that_cannot_run_is_said_and_fails_where_all_must_run(self):
        fork = [c for c in T.CHECKS if c.name == "FORK-CHANGES.yaml"]
        failed, said = self.go(*fork)
        self.assertEqual((failed, said[0][:27]), ([], "NOT RUN  FORK-CHANGES.yaml:"))
        self.assertEqual(self.go(*fork, everything=True)[0], ["FORK-CHANGES.yaml"])

    def test_the_check_that_reads_toml_is_not_run_on_a_python_that_cannot(self):
        check, = (c for c in T.CHECKS if c.cmd == T.script("unsafe_owners.py"))
        for version, why in (((3, 9, 6), "unsafe_owners.py needs Python 3.11"), ((3, 11, 0), "None")):
            with mock.patch.object(T.sys, "version_info", version):
                self.assertTrue(str(T.missing(check, None)).startswith(why), version)

    def test_a_check_compares_only_when_there_is_a_base(self):
        c = T.Check("x", ("x", "{upstream}"), ("--commits", "{base}..HEAD"))
        self.assertEqual(T.command(c, None, "UP"), ["x", "UP"])
        self.assertEqual(T.command(c, "BASE", "UP"), ["x", "UP", "--commits", "BASE..HEAD"])


# The real script with a list of one check, which refuses a tree that holds both b and c.
LIST = 'CHECKS = (Check("not both", script("a.py")),)\n\n\nif __name__ =='
BOTH = """import subprocess, sys
files = subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.split()
parents = subprocess.run(["git", "log", "-1", "--format=%P"], capture_output=True, text=True, check=True).stdout.split()
print("parents", *parents)
sys.exit("b" in files and "c" in files)
"""


def with_one_check(root):
    """Puts into root the real tree_checks.py whose list is the one check above."""
    scripts = Path(root, ".github/scripts")
    scripts.mkdir(parents=True, exist_ok=True)
    text = Path(T.__file__).read_text(encoding="utf-8")
    (scripts / "tree_checks.py").write_text(text.replace("if __name__ ==", LIST), encoding="utf-8")
    (scripts / "a.py").write_text(BOTH, encoding="utf-8")


# Runs a script as Python does, and fails when that loads a module of the repository from outside T.CODE.
WATCH = """import importlib.machinery, os, runpy, sys
root, code, script = sys.argv[1] + "/", tuple(sys.argv[2].split()), sys.argv[3]
loader, seen = importlib.machinery.SourceFileLoader, []
read = loader.get_code
def get_code(self, name):
    path = os.path.realpath(self.path)
    if path.startswith(root) and not path[len(root):].startswith(code):
        seen.append(path)
    return read(self, name)
loader.get_code = get_code
sys.argv, sys.path[0] = sys.argv[3:], script.rpartition("/")[0]
try:
    runpy.run_path(script, run_name="__main__")
finally:
    if seen:
        sys.exit(f"loads {seen}")
"""


class Code(unittest.TestCase):
    def watched(self, code):
        """What the checks whose scripts load anything outside code say."""
        checks = [c._replace(cmd=(*T.PY, "-c", WATCH, str(T.ROOT), " ".join(code), str(T.ROOT / c.cmd[2]), *c.cmd[3:]), warns=False)
                  for c in T.CHECKS if any(w.startswith(f"{T.SCRIPTS}/") for w in c.cmd) and "{upstream}" not in c.cmd]
        self.assertGreater(len(checks), 15)
        said = []
        T.run(checks, T.ROOT, say=said.append)
        return [s for s in said if "\nloads [" in s]

    def test_the_scripts_load_no_code_from_elsewhere(self):
        """The merge bot takes T.CODE from main; code that is not named there would run as a pull request wrote it."""
        self.assertEqual(self.watched(T.CODE), [])
        # The watch sees what it looks for.
        self.assertEqual(len(self.watched(T.CODE[:1])), 2)


class Merged(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.git("init", "-q", "-b", "main")
        with_one_check(self.root)
        self.commit("a", "1\n")
        self.git("switch", "-q", "-c", "topic")
        self.topic = self.commit("b", "1\n")
        self.git("switch", "-q", "main")

    def git(self, *args):
        env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t",
                   GIT_COMMITTER_EMAIL="t@t", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull)
        return subprocess.run(["git", *args], cwd=self.root, env=env, check=True, capture_output=True,
                              text=True).stdout.strip()

    def commit(self, path, text):
        (self.root / path).write_text(text)
        self.git("add", "-A")
        self.git("commit", "-qm", "c")
        return self.git("rev-parse", "HEAD")

    def test_two_changes_that_are_green_apart_fail_together(self):
        for reviewed in (False, True):
            self.assertTrue(T.on_merge("main", self.topic, self.root, reviewed)[0])
        main = self.commit("c", "1\n")
        before = self.git("status", "--porcelain")
        for reviewed in (False, True):
            passed, said = T.on_merge("main", self.topic, self.root, reviewed)
            self.assertFalse(passed)
            # The tree is a commit whose history the checks can read, and the checkout stays as it was.
            self.assertIn(f"FAILED   not both\nparents {main} {self.topic}", said)
        self.assertEqual((self.git("status", "--porcelain"), self.git("rev-parse", "HEAD")), (before, main))

    def test_only_a_reviewed_head_runs_its_own_scripts(self):
        self.git("switch", "-q", "topic")
        head = self.commit(".github/scripts/a.py", "import sys\nsys.exit('mine')\n")
        self.git("switch", "-q", "main")
        self.assertEqual(T.on_merge("main", head, self.root)[0], True)
        passed, said = T.on_merge("main", head, self.root, reviewed=True)
        self.assertEqual((passed, "mine" in said), (False, True))

    def test_only_a_reviewed_head_brings_the_code_its_scripts_load(self):
        # The reader of the YAML documents lies outside the folder of the scripts.
        reader = T.CODE[1]
        (self.root / reader).parent.mkdir(parents=True)
        self.commit(reader, "")
        main = self.commit(".github/scripts/a.py", f"import runpy\nrunpy.run_path({reader!r})\n")
        self.git("switch", "-q", "-C", "topic")
        head = self.commit(reader, "import sys\nsys.exit('mine')\n")
        self.assertEqual(T.on_merge(main, head, self.root)[0], True)
        passed, said = T.on_merge(main, head, self.root, reviewed=True)
        self.assertEqual((passed, "mine" in said), (False, True))
        # A folder of the change's own in the place of the reader's is refused, and nothing is written through it.
        with tempfile.TemporaryDirectory() as elsewhere:
            shutil.rmtree(self.root / "docs")
            (self.root / "docs").symlink_to(elsewhere)
            head = self.commit("d", "1\n")
            with self.assertRaises(subprocess.CalledProcessError):
                T.on_merge(main, head, self.root)
            self.assertEqual(os.listdir(elsewhere), [])

    def test_a_conflict_is_no_pass(self):
        self.commit("b", "2\n")
        with self.assertRaises(subprocess.CalledProcessError):
            T.on_merge("main", self.topic, self.root)
        done = subprocess.run([*T.PY, ".github/scripts/tree_checks.py", "--merge", "main", self.topic], cwd=self.root,
                              capture_output=True, text=True)
        self.assertEqual(done.returncode, 1)
        self.assertIn("can't be merged", done.stdout)


if __name__ == "__main__":
    unittest.main()
