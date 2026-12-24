"""model_hardware.py: a model passes only when the processor agrees with it and a planted error is found."""
import importlib.util
import unittest

import model_hardware as m


class Judge(unittest.TestCase):
    CLEAN = (0, "34 instructions compared")
    FOUND = (1, "DIFFERS  subsReg in 3 of 2000, first subsReg-7: nzcv")

    def judge(self, clean, planted):
        return m.judge("arm64", clean, planted, m.MODELS["arm64"][3])

    def test_agreement_and_a_found_error_pass(self):
        self.assertEqual(self.judge(self.CLEAN, self.FOUND), [])

    def test_each_model_has_its_own_place(self):
        found = {"x86": "DIFFERS  baseline ShiftImm Sar [49c1ff01] in 1 of 32, first at input 0: flags",
                 "arm64": self.FOUND[1]}
        for name, (*_, seen) in m.MODELS.items():
            self.assertEqual([other for other, line in found.items() if seen.search(line)], [name])

    def test_a_difference_fails(self):
        self.assertIn("differs from this processor", self.judge(self.FOUND, self.FOUND)[0])

    def test_an_error_that_is_not_found_fails(self):
        self.assertIn("did not find", self.judge(self.CLEAN, self.CLEAN)[0])

    def test_an_error_found_in_the_wrong_place_fails(self):
        self.assertIn("did not find", self.judge(self.CLEAN, (1, "DIFFERS  movZ in 1 of 2000"))[0])

    def test_a_comparison_that_crashes_finds_nothing(self):
        self.assertIn("did not find", self.judge(self.CLEAN, (134, self.FOUND[1]))[0])


@unittest.skipUnless((m.ROOT / "arm64-model").exists(), "ci_controls.py runs a copy of .github/ alone")
class Sources(unittest.TestCase):
    def test_every_plant_finds_its_line_once(self):
        for name, (_, _, (file, old, new), _) in m.MODELS.items():
            text = (m.ROOT / file).read_text(encoding="utf-8")
            self.assertNotEqual(m.plant(text, old, new), text, name)

    def test_the_arm64_inputs_are_the_same_each_time(self):
        path = m.ROOT / "arm64-model/test/hardware/inputs.py"
        spec = importlib.util.spec_from_file_location("a64_inputs", path)
        inputs = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(inputs)
        for name in inputs.FORMS:
            line = inputs.case(name, 5)
            self.assertEqual(line, inputs.case(name, 5))
            self.assertEqual(len(line.split("\t")), 7)


if __name__ == "__main__":
    unittest.main()
