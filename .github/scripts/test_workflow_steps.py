"""What holds for the steps of every workflow file."""
import re
import unittest

import ci_slots as S

PIPED = re.compile(r'\|\s*tee\b[^\n|]*\$GITHUB_OUTPUT')


def hides_a_crash(step: str, defaults: str) -> bool:
    """Whether a program that crashes in this step leaves an empty output and a green step."""
    named = re.search(r"(?m)^ *shell: bash\b", step) or re.search(r"(?m)^ *shell: bash\b", defaults)
    return bool(PIPED.search(step)) and not named


class Steps(unittest.TestCase):
    def test_an_answer_that_goes_through_a_pipe_fails_with_its_program(self):
        """GitHub sets pipefail only where bash is named. Without it the end of the pipe decides."""
        asked = 0
        for path in sorted(S.WORKFLOWS.glob("*.yml")):
            for job_id, block in S.job_blocks(path.read_text(encoding="utf-8")).items():
                head, _, steps = block.partition("    steps:\n")
                for step in re.split(r"(?m)^      - ", steps):
                    asked += bool(PIPED.search(step))
                    self.assertFalse(hides_a_crash(step, head), f"{path.name}: {job_id}: name bash in the step:\n{step}")
        self.assertGreater(asked, 0)

    def test_a_step_with_a_pipe_needs_a_named_bash(self):
        step = 'run: python3 -B x.py | tee -a "$GITHUB_OUTPUT"\n'
        self.assertTrue(hides_a_crash(step, "    runs-on: ubuntu-latest\n"))
        self.assertFalse(hides_a_crash("        shell: bash\n        " + step, ""))
        self.assertFalse(hides_a_crash(step, "    defaults:\n      run:\n        shell: bash\n"))
        self.assertFalse(hides_a_crash('run: python3 -B x.py >> "$GITHUB_OUTPUT"\n', ""))


if __name__ == "__main__":
    unittest.main()
