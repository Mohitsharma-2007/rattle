# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Tests for unsafe_owners.py: small trees with one thing wrong each, trees that must pass, and the tree itself.

The small trees give each Cargo.toml as a dict, so these tests also run on a Python with no tomllib.
"""
import os
import posixpath
import unittest

import unsafe_owners as U
from automerge_gate import owner_rules

OWNERS = """\
* @o
/crates/
/examples/
/crates/kernel/ @o
"""
SAFE = "// Copyright 2026\n\n//! What the crate is for.\n#![forbid(unsafe_code)]\npub fn f() {}\n"
OPEN = "//! What the crate is for.\n#![allow(unsafe_code)]\npub fn f() { unsafe {} }\n"


def manifest(name, *uses, **more):
    return {"package": {"name": name}, "dependencies": {u: {"path": f"../{u}"} for u in uses}, **more}


class Small:
    """A small tree of packages in crates/. Each keyword gives one: the text of its library, and what it uses."""

    def __init__(self, **crates):
        self.files, self.manifests = {}, {}
        for name, (text, *uses) in crates.items():
            self.add(f"crates/{name}", manifest(name, *uses), {} if text is None else {"src/lib.rs": text})

    def add(self, folder, doc, files):
        self.manifests[folder] = doc
        self.files.update({posixpath.join(folder, f): text for f, text in {"Cargo.toml": "", **files}.items()})
        return self

    def rows(self, owners=OWNERS):
        return U.judged(sorted(self.files), self.manifests, self.files.__getitem__, owner_rules(owners))

    def verdicts(self, owners=OWNERS):
        return {folder: verdict for folder, verdict, _ in self.rows(owners)}

    def unread(self):
        return [(folder, why) for folder, verdict, why in self.rows() if verdict == "UNREAD"]


class Rule(unittest.TestCase):
    def test_unsafe_code_that_an_owned_crate_depends_on_needs_an_owner(self):
        got = Small(kernel=(SAFE, "store"), store=(OPEN,)).verdicts()
        self.assertEqual(got, {"crates/kernel": "owned", "crates/store": "UNOWNED"})

    def test_an_owner_settles_it(self):
        got = Small(kernel=(SAFE, "store"), store=(OPEN,)).verdicts(OWNERS + "/crates/store/ @o\n")
        self.assertEqual(got["crates/store"], "owned")

    def test_an_owner_of_some_of_its_files_does_not(self):
        got = Small(kernel=(SAFE, "store"), store=(OPEN,)).verdicts(OWNERS + "/crates/store/src/ @o\n")
        self.assertEqual(got["crates/store"], "UNOWNED")

    def test_a_crate_that_forbids_unsafe_code_passes(self):
        self.assertEqual(Small(kernel=(SAFE, "store"), store=(SAFE,)).verdicts()["crates/store"], "safe")

    def test_a_dependency_of_a_dependency_counts(self):
        got = Small(kernel=(SAFE, "terms"), terms=(SAFE, "store"), store=(OPEN,)).verdicts()
        self.assertEqual((got["crates/terms"], got["crates/store"]), ("safe", "UNOWNED"))

    def test_a_program_that_has_both_brings_them_together(self):
        got = Small(kernel=(SAFE,), fast=(OPEN,), cli=(SAFE, "kernel", "fast")).verdicts()
        self.assertEqual(got, {"crates/kernel": "owned", "crates/fast": "UNOWNED", "crates/cli": "safe"})

    def test_the_program_that_uses_owned_code_counts_itself(self):
        small = Small(kernel=(SAFE,)).add("crates/cli", manifest("cli", "kernel"), {"src/main.rs": OPEN})
        self.assertEqual(small.verdicts()["crates/cli"], "UNOWNED")

    def test_a_crate_apart_may_hold_unsafe_code(self):
        small = Small(kernel=(SAFE,), alone=(OPEN,))
        got = small.add("examples/host", manifest("host"), {"src/main.rs": OPEN}).verdicts()
        self.assertEqual((got["crates/alone"], got["examples/host"]), ("apart", "apart"))

    def test_a_package_with_no_crate_root_is_not_called_safe(self):
        folder, verdict, why = Small(kernel=(SAFE, "odd"), odd=(None,)).rows()[1]
        self.assertEqual((folder, verdict), ("crates/odd", "UNOWNED"))
        self.assertIn("the owned crates/kernel is built with it, and it has no library or program", why)

    def test_it_says_which_program_has_both_and_what_to_change(self):
        lacks = "src/lib.rs does not begin with #![forbid(unsafe_code)]"
        rows = Small(kernel=(SAFE,), fast=(OPEN,), cli=(OPEN, "kernel", "fast")).rows()
        self.assertEqual([why for _, verdict, why in rows if verdict == "UNOWNED"],
                         [f"it is built with the owned crates/kernel, and crates/cli/{lacks}",
                          f"crates/cli is built with it and with the owned crates/kernel, and crates/fast/{lacks}"])


class Roots(unittest.TestCase):
    def test_deny_is_not_forbid(self):
        for first in ("#![deny(unsafe_code)]", "#![cfg_attr(not(test), forbid(unsafe_code))]",
                      "#![forbid(unsafe_code)] // but"):
            with self.subTest(first):
                self.assertFalse(U.forbids_unsafe(f"//! Words.\n{first}\npub fn f() {{}}\n"))

    def test_an_attribute_that_a_comment_or_a_string_holds_does_not_count(self):
        for text in ("/*\n#![forbid(unsafe_code)]\n*/\npub fn f() {}\n",
                     'pub const TEXT: &str = "\n#![forbid(unsafe_code)]\n";\n',
                     "#![allow(unsafe_code)]\n#![forbid(unsafe_code)]\n",
                     "#!/usr/bin/env run\n#![forbid(unsafe_code)]\n", ""):
            with self.subTest(text):
                self.assertFalse(U.forbids_unsafe(text))

    def test_comments_and_blank_lines_may_come_first(self):
        self.assertTrue(U.forbids_unsafe(SAFE))
        self.assertTrue(U.forbids_unsafe("\n  // a\n\t//! b\n   #![forbid(unsafe_code)]   \nfn main() {}\n"))

    def test_each_program_of_a_package_counts(self):
        programs = ("src/main.rs", "src/bin/one.rs", "src/bin/two/main.rs", "extra/main.rs")
        doc = manifest("tools", "kernel", bin=[{"name": "extra", "path": "extra/main.rs"}])
        for odd in (None, *programs):
            with self.subTest(odd):
                files = {p: OPEN if p == odd else SAFE for p in programs}
                files.update({"src/lib.rs": SAFE, "src/bin/two/help.rs": OPEN})
                got = Small(kernel=(SAFE,)).add("crates/tools", doc, files).verdicts()
                self.assertEqual(got["crates/tools"], "UNOWNED" if odd else "safe")

    def test_a_build_script_counts(self):
        for said, script, verdict in ((None, "build.rs", "UNOWNED"), (True, "build.rs", "UNOWNED"),
                                      ("tools/make.rs", "tools/make.rs", "UNOWNED"),
                                      (["a.rs", "tools/make.rs"], "tools/make.rs", "UNOWNED"),
                                      (False, "build.rs", "safe"), ("a.rs", "build.rs", "safe")):
            for text in (OPEN, SAFE):
                with self.subTest(build=said, script=script, text=text):
                    doc = manifest("store")
                    if said is not None:
                        doc["package"]["build"] = said
                    files = {"src/lib.rs": SAFE, "a.rs": SAFE, script: text}
                    got = Small(kernel=(SAFE, "store")).add("crates/store", doc, files).verdicts()
                    self.assertEqual(got["crates/store"], verdict if text == OPEN else "safe")

    def test_a_build_script_that_is_not_in_the_tree_is_not_called_safe(self):
        for said in (True, "made.rs"):
            doc = manifest("store")
            doc["package"]["build"] = said
            got = Small(kernel=(SAFE, "store")).add("crates/store", doc, {"src/lib.rs": SAFE}).verdicts()
            self.assertEqual(got["crates/store"], "UNOWNED", said)

    def test_a_root_in_another_folder_needs_an_owner_too(self):
        small = Small(open=(OPEN,)).add("crates/kernel", manifest("kernel", lib={"path": "../open/src/lib.rs"}), {})
        self.assertEqual(small.verdicts()["crates/kernel"], "UNOWNED")

    def test_a_root_that_is_not_in_the_tree_is_not_called_safe(self):
        doc = manifest("cli", "kernel", bin=[{"name": "made", "path": "made/main.rs"}])
        got = Small(kernel=(SAFE,)).add("crates/cli", doc, {"src/main.rs": SAFE}).verdicts()
        self.assertEqual(got["crates/cli"], "UNOWNED")

    def test_a_package_inside_another_is_its_own(self):
        small = Small(kernel=(SAFE, "store"), store=(SAFE,))
        got = small.add("crates/store/fuzz", manifest("fuzz"), {"src/main.rs": OPEN}).verdicts()
        self.assertEqual((got["crates/store"], got["crates/store/fuzz"]), ("safe", "apart"))


class Dependencies(unittest.TestCase):
    """The kernel's Cargo.toml says one thing more. Is the store built with it?"""

    def small(self, **more):
        return Small(store=(OPEN,)).add("crates/kernel", manifest("kernel", **more), {"src/lib.rs": SAFE})

    def built_with(self, small):
        self.assertEqual(small.unread(), [])
        return small.verdicts()["crates/store"] == "UNOWNED"

    def test_a_build_scripts_dependency_counts(self):
        for kind in ("build-dependencies", "build_dependencies"):
            with self.subTest(kind):
                self.assertTrue(self.built_with(self.small(**{kind: {"store": {"path": "../store"}}})))

    def test_one_for_a_single_system_counts(self):
        said = {"cfg(unix)": {"dependencies": {"store": {"path": "../store"}}}}
        self.assertTrue(self.built_with(self.small(target=said)))

    def test_one_under_another_name_counts(self):
        self.assertTrue(self.built_with(self.small(dependencies={"s": {"package": "store", "path": "../store"}})))

    def test_a_tests_own_is_left_out(self):
        self.assertFalse(self.built_with(self.small(**{"dev-dependencies": {"store": {"path": "../store"}}})))

    def test_one_from_elsewhere_is_no_package_of_the_tree(self):
        self.assertFalse(self.built_with(self.small(dependencies={"store": "1.0", "other": {"version": "1"}})))

    def test_one_that_the_workspace_gives_counts(self):
        given = {"workspace": {"dependencies": {"store": {"path": "crates/store"}, "other": "1.0"}}}
        uses = {"store": {"workspace": True}, "other": {"workspace": True}}
        self.assertTrue(self.built_with(self.small(dependencies=uses).add("", given, {})))
        # A package may name its workspace, and then the one above it is not asked.
        far = self.small(dependencies=uses).add("", {"workspace": {}}, {})
        far.manifests["crates/kernel"]["package"]["workspace"] = "../../far"
        given = {"workspace": {"dependencies": {"store": {"path": "../crates/store"}, "other": "1.0"}}}
        self.assertTrue(self.built_with(far.add("far", given, {})))

    def test_a_path_that_leads_nowhere_is_followed_by_the_name(self):
        self.assertTrue(self.built_with(self.small(dependencies={"store": {"path": "copied/here/store"}})))
        self.assertTrue(self.built_with(self.small(dependencies={"s": {"package": "store", "path": "copied"}})))

    def test_what_cannot_be_followed_fails(self):
        for more in ({"dependencies": {"gone": {"path": "../gone"}}},
                     {"dependencies": {"store": {"workspace": True}}},
                     {"patch": {"crates-io": {"serde": {"path": "../store"}}}},
                     {"replace": {"serde:1.0.0": {"path": "../store"}}}):
            with self.subTest(more):
                got = self.small(**more).unread()
                self.assertEqual([folder for folder, _ in got], ["crates/kernel"], got)
        self.assertEqual([f for f, _ in self.small().add("crates/old", {"project": {}}, {}).unread()], ["crates/old"])

    def test_a_patch_with_no_path_is_left_alone(self):
        self.assertEqual(self.small(patch={"crates-io": {"serde": {"git": "https://example.org/a"}}}).unread(), [])


@unittest.skipUnless(U.tomllib or os.environ.get("CI"), "reading a Cargo.toml needs Python 3.11")
class Text(unittest.TestCase):
    def test_a_dependency_counts_however_it_is_written(self):
        given = {"dependencies": {"store": {"path": "crates/store"}}}
        manifests = {"crates/store": manifest("store"), "": {"workspace": given}}
        for written in ('[dependencies]\nstore = { path = "../store" }\n',
                        "[dependencies]\nstore.path = '../store'\n",
                        '[dependencies.store]\nversion = "1"\n"path" = "../store"\n',
                        '[dependencies]\nstore = { features = [\n    "a",\n], path = "../store" }\n',
                        '[dependencies]\nstore = { path = "../st\\u006Fre" }\n',
                        '["target"."cfg(unix)"."dependencies"]\nstore.workspace = true\n'):
            with self.subTest(written):
                manifests["crates/kernel"] = U.parsed(f'[package]\nname = "kernel"\n\n{written}')
                self.assertEqual(U.uses("crates/kernel", manifests, {}), ({"crates/store"}, []))

    def test_what_is_no_dependency(self):
        for written in ('[dependencies]\n# store = { path = "../store" }\n',
                        '[dependencies]\nstore = "1.0" # path = "../store"\n',
                        '[package.metadata.docs]\nstore = { path = "../store" }\n', "[features]\npath = []\n"):
            with self.subTest(written):
                manifests = {"crates/kernel": U.parsed(f'[package]\nname = "kernel"\n\n{written}')}
                self.assertEqual(U.uses("crates/kernel", manifests, {}), (set(), []))

    def test_one_that_is_no_toml_fails(self):
        self.assertEqual([f for f, _ in Small().add("crates/odd", U.parsed("[package"), {}).unread()], ["crates/odd"])


@unittest.skipUnless((U.ROOT / ".git").exists(), "ci_controls.py runs a copy that git does not know")
@unittest.skipUnless(U.tomllib or os.environ.get("CI"), "reading a Cargo.toml needs Python 3.11")
class Tree(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files, cls.manifests, read = U.tree()
        cls.read, cls.owners = staticmethod(read), read(".github/CODEOWNERS")

    def rows(self, owners):
        return U.judged(self.files, self.manifests, self.read, owner_rules(owners))

    def test_no_unsafe_code_of_the_tree_lacks_an_owner(self):
        rows = self.rows(self.owners)
        self.assertEqual([r for r in rows if r[1] in ("UNOWNED", "UNREAD")], [],
                         "python3 -B .github/scripts/unsafe_owners.py says how to settle it")
        # The check is no empty one: it finds packages of each kind, and the kernels among the owned.
        self.assertLessEqual({"owned", "safe", "apart"}, {verdict for _, verdict, _ in rows})
        self.assertIn(("antt/kernels/judge", "owned"), {(f, v) for f, v, _ in rows})

    def test_without_their_owners_the_unsafe_crates_beneath_the_kernel_are_named(self):
        theirs = ("/antt/crates/antt-appendvec/", "/antt/crates/antt-process-sys/", "/antt/crates/antt-values/")
        lines = [line for line in self.owners.splitlines() if not line.startswith(theirs)]
        self.assertEqual(len(lines) + 3, len(self.owners.splitlines()))
        self.assertEqual([f for f, verdict, _ in self.rows("\n".join(lines)) if verdict == "UNOWNED"],
                         ["antt/crates/antt-appendvec", "antt/crates/antt-process-sys", "antt/crates/antt-values"])

    def test_the_images_of_the_bootstrap_are_built_with_antt(self):
        named = {doc["package"]["name"]: {folder} for folder, doc in self.manifests.items() if "package" in doc}
        found, lost = U.uses("rattle/bootstrap/image", self.manifests, named)
        self.assertEqual(lost, [])
        self.assertIn("antt/crates/antt-process-sys", found)


if __name__ == "__main__":
    unittest.main()
