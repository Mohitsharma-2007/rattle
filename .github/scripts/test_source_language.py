# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""source_language.py: each planted file or line in the wrong language is refused, and upstream's Rust is not."""
import unittest

import source_language as S

BUILT = {"http", "ui"}
GOOD = ["antt/crates/antt/src/lib.rs", "antt/Cargo.toml", "rattle/tests/dialect/unions/src/main.rs",
        "rattle/compiler/driver/src/modules.rt", "rattle/bootstrap/image/Cargo.toml",
        "stack/http/src/lib.rs", "stack/http/src/head.rt", "stack/http/src/read_head.rs",
        "stack/ui-web/examples/counter.rs", "stack/crypto/aead/src/lib.rt", "stack/test.sh"]


def kinds(problems):
    return sorted(p.split(":", 1)[0] for p in problems)


class State(unittest.TestCase):
    def test_upstreams_rust_and_the_stack_of_today_pass(self):
        self.assertEqual(S.state_problems(GOOD, BUILT), [])

    def test_a_rust_file_in_a_new_place_is_refused(self):
        for f in ("tools/fast/src/main.rs", "newthing/lib.rs", ".github/scripts/x.rs", "win-model/a.rs"):
            self.assertEqual(kinds(S.state_problems(GOOD + [f], BUILT)), ["rust-outside"], f)

    def test_cargo_never_builds_the_stack(self):
        for f in ("stack/http/Cargo.toml", "stack/Cargo.lock", "stack/ui/build.rs"):
            self.assertEqual(kinds(S.state_problems(GOOD + [f], BUILT)), ["cargo"], f)

    def test_a_new_cargo_crate_is_refused_and_upstreams_are_not(self):
        self.assertEqual(kinds(S.state_problems(GOOD + ["rattle/tools/new/Cargo.toml"], BUILT)), ["cargo"])
        self.assertEqual(S.state_problems(GOOD + ["antt/crates/new/Cargo.toml", "antt/crates/new/src/lib.rs"], BUILT), [])

    def test_a_crate_that_rattle_would_never_build_is_refused(self):
        for root in ("stack/orm/src/lib.rs", "stack/orm/src/main.rs"):
            self.assertEqual(kinds(S.state_problems(GOOD + [root], BUILT)), ["crate-not-built"], root)
        self.assertEqual(S.state_problems(GOOD + ["stack/orm/src/lib.rs"], BUILT | {"orm"}), [])

    def test_a_rust_file_that_only_rustc_reaches_is_refused(self):
        self.assertEqual(kinds(S.state_problems(GOOD + ["stack/http/benches/speed.rs"], BUILT)), ["rustc-only"])
        self.assertEqual(S.state_problems(GOOD + ["stack/ui-web/examples/new.rs"], BUILT), [])

    def test_a_module_with_two_files_is_refused(self):
        self.assertEqual(kinds(S.state_problems(GOOD + ["stack/http/src/head.rs"], BUILT)), ["two-files"])
        self.assertEqual(kinds(S.state_problems(GOOD + ["stack/http/src/head/mod.rs"], BUILT)), ["two-files"])

    def test_the_crates_are_read_from_test_sh(self):
        text = 'x\nCRATES=(\n  "no-panic:no_panic:"\n  "ui-state:ui_state:ui"\n)\n  "decoy:not_a_crate:"\n'
        self.assertEqual(S.crates(text), {"no-panic", "ui-state"})
        self.assertEqual(S.crates("no list"), set())


class Delta(unittest.TestCase):
    def test_one_more_test_hidden_from_rattle_is_refused(self):
        old = S.hidden({"stack/ui/src/tests.rs": f"{S.HIDDEN}\nfn a() {{}}\n"})
        more = S.hidden({"stack/ui/src/tests.rs": f"{S.HIDDEN}\nfn a() {{}}\n{S.HIDDEN}\nfn b() {{}}\n"})
        self.assertEqual(kinds(S.delta_problems([], [], old, more)), ["hidden-from-rattle"])
        self.assertEqual(S.delta_problems([], [], old, old), [])
        self.assertEqual(S.delta_problems([], [], more, old), [])

    def test_a_mark_that_moves_inside_its_crate_is_no_news(self):
        old = S.hidden({"stack/ui/src/tests.rs": S.HIDDEN})
        new = S.hidden({"stack/ui/src/tests/html.rs": S.HIDDEN})
        self.assertEqual(S.delta_problems([], [], old, new), [])

    def test_a_new_crate_may_not_start_with_a_hidden_test(self):
        self.assertEqual(kinds(S.delta_problems([], [], {}, S.hidden({"stack/orm/src/tests.rs": S.HIDDEN}))),
                         ["hidden-from-rattle"])

    def test_a_proved_file_renamed_to_rs_is_refused(self):
        old, new = ["stack/http/src/head.rt"], ["stack/http/src/head.rs"]
        self.assertEqual(kinds(S.delta_problems(old, new, {}, {})), ["contracts-lost"])
        self.assertEqual(S.delta_problems(old, ["stack/http/src/other.rs"], {}, {}), [])
        self.assertEqual(S.delta_problems(["stack/a.rs"], ["stack/a.rt"], {}, {}), [])


if __name__ == "__main__":
    unittest.main()
