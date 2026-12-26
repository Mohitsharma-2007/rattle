"""Test tools/hooks/pre-push: a failed upstream fetch skips only the fork-changes check."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HOOK = ROOT / "tools/hooks/pre-push"

BAD_MISTAKES = """schema: mistakes
enforcement:
  slow-thing:
  - gate:tools/gone.sh
lessons:
  slow-thing:
    cause: it was slow
    prevention: keep it fast
    guards: [tools/gone.sh]
"""


class PrePushHookTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name)
        self.repo = self.base / "repo"
        self.remote = self.base / "remote.git"
        self.missing = self.base / "no-such-upstream.git"
        inherited_git = {
            "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_PREFIX",
        }
        self.env = {
            **{k: v for k, v in os.environ.items() if k not in inherited_git},
            "HOME": str(self.base),
            "GIT_CONFIG_GLOBAL": str(self.base / "gitconfig"),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_TERMINAL_PROMPT": "0",
        }
        self.git("init", "-q", "-b", "main", str(self.repo))
        self.git("-C", str(self.repo), "config", "user.name", "t")
        self.git("-C", str(self.repo), "config", "user.email", "t@example.invalid")
        # A git URL rewrite makes the hardcoded upstream fetch fail without network.
        self.git("-C", str(self.repo), "config",
                 f"url.{self.missing.as_uri()}.insteadOf",
                 "https://github.com/anthropics/rattle.git")
        self.git("init", "-q", "--bare", str(self.remote))
        self.git("-C", str(self.repo), "remote", "add", "origin", str(self.remote))

        scripts = self.repo / ".github/scripts"
        scripts.mkdir(parents=True)
        for name in ("fork_changes.py", "mistakes.py"):
            (scripts / name).write_bytes((ROOT / ".github/scripts" / name).read_bytes())
        (self.repo / "README.md").write_text("base\n")
        self.git("-C", str(self.repo), "add", "-A")
        self.commit("base")
        self.base_sha = self.rev("HEAD")
        self.git("-C", str(self.repo), "push", "-q", "-u", "origin", "main")

        # A lesson whose enforcement names a guard that does not exist.
        (self.repo / "MISTAKES.yaml").write_text(BAD_MISTAKES)
        self.git("-C", str(self.repo), "add", "-A")
        self.commit("add a lesson with a missing guard")

        self.git("-C", str(self.repo), "config", "core.hooksPath", str(ROOT / "tools/hooks"))

    def tearDown(self):
        self.tmp.cleanup()

    def git(self, *args):
        subprocess.run(["git", *args], env=self.env, check=True, capture_output=True)

    def commit(self, msg):
        self.git("-C", str(self.repo), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                 "commit", "-q", "-m", msg)

    def rev(self, ref):
        return subprocess.run(["git", "-C", str(self.repo), "rev-parse", ref], env=self.env,
                              check=True, capture_output=True, text=True).stdout.strip()

    def test_failed_fetch_still_refuses_a_mistake_with_no_guard(self):
        push = subprocess.run(["git", "-C", str(self.repo), "push", "origin", "main"],
                              env=self.env, capture_output=True, text=True)
        self.assertNotEqual(push.returncode, 0, push.stdout + push.stderr)
        self.assertIn("could not fetch upstream; fork-changes check NOT RUN", push.stderr)
        self.assertIn("pre-push: fix MISTAKES.yaml", push.stderr)
        self.assertIn("tools/gone.sh", push.stderr)
        remote_main = subprocess.run(["git", "-C", str(self.remote), "rev-parse", "refs/heads/main"],
                                     env=self.env, check=True, capture_output=True, text=True).stdout.strip()
        self.assertEqual(remote_main, self.base_sha)


if __name__ == "__main__":
    unittest.main()
