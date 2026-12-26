"""compiler_key.py names the compiler's sources: all of them, nothing else, and the same way in every workflow."""
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import compiler_key as K

WORKFLOWS = K.ROOT / ".github/workflows"


class Key(unittest.TestCase):
    def test_the_key_changes_with_a_source_and_not_with_a_page(self):
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                subprocess.run(["git", "-C", folder, "-c", "user.name=t", "-c", "user.email=t@example.com",
                                "-c", "commit.gpgsign=false", *args], check=True, capture_output=True)

            def after(path, text):
                to = Path(folder, path)
                to.parent.mkdir(parents=True, exist_ok=True)
                to.write_text(text)
                git("add", "-A")
                git("commit", "-q", "--allow-empty", "-m", "x")
                return K.key(K.files(folder))

            git("init", "-q")
            Path(folder, "antt").mkdir()
            Path(folder, "antt/Cargo.lock").write_text("1")
            Path(folder, "x86-model").mkdir()
            Path(folder, "x86-model/x.lean").write_text("1")
            first = after("rattle/compiler/cli/src/main.rt", "1")
            self.assertRegex(first, r"^compiler-Linux-[0-9a-f]{64}$")
            for page in ("rattle/README.md", "rattle/compiler/README.md", "rattle/docs/a.txt", "rattle/tests/a/src/main.rt",
                         "stack/a/src/lib.rs", "README.md"):
                self.assertEqual(after(page, "2"), first, page)
            keys = {first}
            for source in ("antt/Cargo.lock", "rattle/compiler/cli/src/main.rt", "rattle/bootstrap/notices.md",
                           "rattle/new-folder/a", "x86-model/x.lean"):
                keys.add(after(source, "2"))
            self.assertEqual(len(keys), 6)
            Path(folder, "rattle/build").mkdir()
            Path(folder, "rattle/build/rattle").write_text("built")
            self.assertIn(K.key(K.files(folder)), keys)

    def test_a_commit_without_the_sources_has_no_key(self):
        with self.assertRaisesRegex(ValueError, "no file of antt/"):
            K.key({"rattle/a": ("100644", "1"), "x86-model/a": ("100644", "1")})


class Tree(unittest.TestCase):
    """The rule against the files of this repository."""

    def test_no_source_is_a_link_to_a_file_that_does_not_count(self):
        """A link's own id says only where it leads."""
        found = K.files()
        links = [path for path, (mode, _) in found.items() if mode == "120000"]
        self.assertGreater(len(links), 100)
        missed = []
        for path in links:
            to = os.path.normpath(os.path.join(os.path.dirname(path), os.readlink(K.ROOT / path)))
            if to not in found and not any(it.startswith(to + "/") for it in found):
                missed.append(f"{path} -> {to}")
        self.assertEqual(missed, [])

    def test_every_crate_and_library_of_the_compiler_counts(self):
        """The bootstrap's own lists: the crates it compiles, and the libraries whose hashes it stores."""
        script = 'set -euo pipefail; cd "$1/rattle"; dependencies() { [ "$1" = library/core ] || echo library/core; ' \
                 "sed -En 's|^ *(deps = \\[)?\"//([^\"]*).*|\\2|p' \"${1%:*}/BUILD.bazel\"; }; dependencies \"$2\""
        seen, waiting = set(), ["compiler/cli/rattle", "compiler/cli/bootstrap"]
        while waiting:
            crate = waiting.pop()
            if crate not in seen:
                seen.add(crate)
                waiting += subprocess.run(["bash", "-c", script, "-", str(K.ROOT), crate], check=True,
                                          capture_output=True, text=True).stdout.split()
        self.assertGreater(len(seen), 50)
        libraries = re.findall(r'"//(logic/[^"]*)": "', (K.ROOT / "rattle/bazel/BUILD.bazel").read_text())
        self.assertGreater(len(libraries), 20)
        for folder in {it.split(":")[0] for it in seen} | set(libraries):
            self.assertTrue(K.counts(f"rattle/{folder}/src/lib.rt"), folder)

    def test_a_workflow_reads_both_names(self):
        said = subprocess.run([sys.executable, "-B", K.__file__], check=True, capture_output=True, text=True).stdout
        self.assertRegex(said, r"^key=compiler-Linux-([0-9a-f]{64})\ntrial=trial-compiler-\1\n$")


class Workflows(unittest.TestCase):
    def test_a_push_starts_the_build_for_exactly_the_sources(self):
        text = (WORKFLOWS / "bootstrap.yml").read_text()
        paths = re.search(r"(?m)^    paths:\n((?:      - .*\n)+)", text)[1]
        self.assertEqual(re.findall(r'- "(.*)"', paths), K.filters())

    def test_every_compiler_in_the_cache_has_this_key(self):
        """One that names its sources in another way would never be found, or found for other sources."""
        users = []
        for path in sorted(WORKFLOWS.glob("*.yml")):
            text = path.read_text()
            steps = [it for it in re.split(r"(?m)^      - ", text) if re.search(r"uses: actions/cache", it)
                     and "path: rattle/build/rattle\n" in it]
            for step in steps:
                users.append(path.name)
                key = re.search(r"\n          key: \$\{\{ (?:steps\.sources|needs\.compiler)\.outputs(\.key|\[inputs\.name\]) \}\}\n", step)
                self.assertIsNotNone(key, path.name)
                # Only last-compiler.yml builds for a commit that may not be on main, under the name its caller says.
                if key[1] != ".key":
                    self.assertIn("actions/cache/save", step)
                    self.assertEqual(path.name, "last-compiler.yml")
                self.assertNotRegex(step, r"restore-keys: (?!compiler-Linux-\n|\|\n            \$\{\{ steps\.sources\.outputs"
                                          r"\.trial \}\}\n            compiler-Linux-\n)", path.name)
            if steps:
                self.assertRegex(text, r"\n        id: sources\n(?:        if: .*\n)?        run: python3 -B "
                                       r"(own/)?\.github/scripts/compiler_key\.py( \.)? >> \"\$GITHUB_OUTPUT\"\n", path.name)
        self.assertLessEqual({"bootstrap.yml", "crypto-proofs.yml", "last-compiler.yml", "rattle-programs.yml"}, set(users))

    def test_main_keeps_its_own_compiler_and_no_trial(self):
        """A compiler of a commit that is not on main, under main's name, would be taken for main's."""
        names = {path.name: found[1] for path in WORKFLOWS.glob("*.yml")
                 if (found := re.search(r"uses: \./\.github/workflows/last-compiler\.yml\n(?:    .*\n)*?      name: (\w+)\n",
                                        path.read_text()))}
        self.assertEqual(names, {"bootstrap.yml": "key", "prove-crates.yml": "trial"})
        self.assertFalse(K.TRIAL.startswith(K.PREFIX))

    def test_the_programs_run_only_with_the_compiler_of_these_sources(self):
        """An older compiler made the job red for programs that need a newer one, whatever the change was."""
        text = (WORKFLOWS / "rattle-programs.yml").read_text()
        self.assertNotIn("restore-keys", text)
        for job in ("programs", "crates"):
            self.assertIn(f"\n  {job}:\n    needs: [ready, compiler]\n    if: needs.compiler.outputs.found == 'true'\n", text)
        self.assertEqual(text.count("      - *compiler\n"), 1)
        self.assertIn("      key: ${{ steps.sources.outputs.key }}\n", text)
        # These steps can run after another test fails, but only if the compiler was restored.
        for name in ("Build the changed parts of a crate", "Run the WebAssembly cases", "Test cargo rattle with this compiler"):
            self.assertIn(f"- name: {name}\n"
                          "        if: ${{ !cancelled() && steps.compiler.outcome == 'success' }}\n", text)
        step = text[text.index("- name: Name the compiler that is missing\n"):]
        script = re.search(r"        run: \|\n((?:          .*\n)+)", step)[1]
        for event, code, word in (("pull_request", 0, "notice"), ("workflow_dispatch", 1, "error"), ("schedule", 1, "error")):
            out = subprocess.run(["bash", "-ec", script], capture_output=True, text=True,
                                 env=dict(os.environ, EVENT=event, KEY="compiler-Linux-1", GITHUB_STEP_SUMMARY=os.devnull))
            self.assertEqual((out.returncode, out.stdout[:len(word) + 4]), (code, f"::{word}::"), event)
            self.assertIn("(compiler-Linux-1) is not in the cache", out.stdout)


if __name__ == "__main__":
    unittest.main()
