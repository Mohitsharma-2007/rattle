# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""stack/test.sh: one run tells every crate that fails, and a crate is only left out when it can't be built.

The script runs on tiny crates with a stand-in for rustc, so it is its own order and its own words that are tested.
"""
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "stack/test.sh"
# A lib.rs or main.rs that says "no build" is refused; one that says "wrong" gives a test program that fails.
RUSTC = """#!/bin/bash
kind=library
while [ $# -gt 0 ]; do
  case $1 in
    --test) kind=tests ;;
    -o) out=$2 ;;
    *.rs) source=$1 ;;
  esac
  shift
done
! grep -q "no build" "$source" || exit 1
[ $kind = library ] || ! grep -q "no tests" "$source" || exit 1
printf '#!/bin/bash\nexit %d\n' "$(grep -c wrong "$source")" > "$out"
chmod +x "$out"
"""


@unittest.skipIf(os.name == "nt", "test.sh runs on Linux and macOS; test.ps1 is for Windows")
class Driver(unittest.TestCase):
    def run_on(self, crates, *names, **variables):
        """(exit code, the crates whose tests ran, the failures listed) for {folder: (its crates, lib.rs, main.rs)}."""
        with tempfile.TemporaryDirectory() as tmp:
            stack, tools = Path(tmp) / "stack", Path(tmp) / "bin"
            tools.mkdir()
            (tools / "rustc").write_text(RUSTC, encoding="utf-8")
            (tools / "rustc").chmod(0o755)
            for folder, (_, *files) in crates.items():
                (stack / folder / "src").mkdir(parents=True)
                for name, text in zip(("lib.rs", "main.rs"), files):
                    (stack / folder / "src" / name).write_text(text, encoding="utf-8")
            rows = "".join(f'  "{folder}:{folder}:{uses}"\n' for folder, (uses, *_) in crates.items())
            text, count = re.subn(r"(?ms)^CRATES=\(\n.*?^\)", lambda _: f"CRATES=(\n{rows})", SCRIPT.read_text(encoding="utf-8"))
            self.assertEqual(count, 1)
            (stack / "test.sh").write_text(text, encoding="utf-8")
            (stack / "reach.sh").write_bytes(SCRIPT.with_name("reach.sh").read_bytes())  # test.sh reads its choice there
            env = {k: v for k, v in os.environ.items() if not k.startswith("STACK_")}
            env.update(variables, PATH=f"{tools}{os.pathsep}{env['PATH']}", STACK_OUT=str(Path(tmp) / "out"))
            ran = subprocess.run(["bash", str(stack / "test.sh"), *names], capture_output=True, text=True, env=env, timeout=60)
        listed = ran.stderr.partition("test.sh: failures\n")[2].splitlines()
        return ran.returncode, re.findall(r"^== (.*)$", ran.stdout, re.M), [line.strip() for line in listed]

    def test_a_failing_crate_does_not_hide_the_next(self):
        crates = {"a": ("", "wrong"), "b": ("a", "fine"), "c": ("", "no tests"), "d": ("", "fine", "no build"), "e": ("", "wrong")}
        self.assertEqual(self.run_on(crates), (1, ["a", "b", "d", "e"], [
            "a: the tests fail", "c: the tests do not build", "d: the program does not build", "e: the tests fail"]))

    def test_what_uses_a_library_that_does_not_build_is_not_built_and_says_why(self):
        crates = {"a": ("", "no build"), "b": ("a", "fine"), "c": ("b", "fine"), "d": ("", "fine")}
        self.assertEqual(self.run_on(crates), (1, ["d"], [
            "a: the library does not build", "b: not built: needs a", "c: not built: needs b"]))
        self.assertEqual(self.run_on(crates, "c")[::2], (1, [
            "a: the library does not build", "b: not built: needs a", "c: not built: needs b"]))

    def test_a_run_with_no_failure_exits_0_and_lists_none(self):
        crates = {"a": ("", "fine"), "b": ("a", "fine", "fine")}
        self.assertEqual(self.run_on(crates), (0, ["a", "b"], []))
        self.assertEqual(self.run_on(crates, "b"), (0, ["b"], []))

    def test_a_clean_build_that_fails_is_told_too(self):
        self.assertEqual(self.run_on({"a": ("", "no build"), "b": ("", "wrong")}, STACK_BUILD_ONLY="1"),
                         (1, [], ["a: the library does not build"]))


if __name__ == "__main__":
    unittest.main()
