"""same_bytes.py says whether two bootstraps gave one compiler, and bootstrap.yml gives it two of them."""
import contextlib
import io
import re
import tempfile
import unittest
from pathlib import Path

import same_bytes

WORKFLOW = Path(__file__).resolve().parents[1] / "workflows/bootstrap.yml"


class SameBytes(unittest.TestCase):
    def run_main(self, first, second):
        with tempfile.TemporaryDirectory() as folder:
            paths = [Path(folder) / name for name in ("one", "two")]
            for path, data in zip(paths, (first, second)):
                path.write_bytes(data)
            with contextlib.redirect_stdout(io.StringIO()) as said:
                return same_bytes.main(list(map(str, paths))), said.getvalue()

    def test_equal_files_pass_with_their_sum(self):
        status, said = self.run_main(b"abc", b"abc")
        self.assertEqual(status, 0)
        self.assertEqual(said.count("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"), 2)

    def test_one_byte_is_enough_to_fail(self):
        status, said = self.run_main(b"abcabc", b"abcaXc")
        self.assertEqual(status, 1)
        self.assertIn("1 of 6 bytes differ, the first at 0x4", said)
        self.assertIn("::error", said)

    def test_a_shorter_or_an_empty_file_fails(self):
        self.assertIn("one has 3 bytes and the other 2", self.run_main(b"abc", b"ab")[1])
        self.assertEqual(self.run_main(b"", b"")[0], 1)

    def test_a_file_is_not_compared_with_itself(self):
        with self.assertRaisesRegex(SystemExit, "one file"):
            same_bytes.main([__file__, __file__])


class Workflow(unittest.TestCase):
    def test_the_two_bootstraps_share_nothing(self):
        """Each has its own folder and artifacts, or the comparison would say nothing."""
        text = WORKFLOW.read_text()
        for job in ("first", "second"):
            body = re.search(rf"(?ms)^  {job}:\n(.*?)(?=^  \w+:\n|\Z)", text)[1]
            self.assertIn("        include: &copies\n" if job == "first" else "        include: *copies\n", body)
            uses = re.findall(r"(?m)^          name: (.+)$", body)
            self.assertTrue(uses)
            for name in uses:
                self.assertIn("${{ matrix.suffix }}", name)
        self.assertEqual(sorted(re.findall(r'(?m)^          - folder: (\S+)$', text)), [".", "again/in/another/folder"])
        self.assertEqual(re.findall(r'(?m)^            suffix: "(.*)"$', text), ["", "-again"])


if __name__ == "__main__":
    unittest.main()
