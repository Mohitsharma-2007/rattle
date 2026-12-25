"""Tests for landing_proofs.py: which proofs a change needs, and which runs count."""
import ast
import contextlib
import datetime as dt
import io
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import landing_proofs as L
import prove_crates

HEAD, OLD, MAIN, OTHER, MERGED = "a" * 40, "b" * 40, "c" * 40, "d" * 40, "e" * 40
LIBRARY = 'rattle_library(name = "x")\n'
LEMMAS = 'antt_library(name = "x")\n'
SUM = "0" * 64


def library(*deps):
    return f'rattle_library(name = "x", deps = [{", ".join(map(repr, deps))}])\n'


FILES = {
    "rattle/library/std/BUILD.bazel": library("//library/os"),
    "rattle/library/os/BUILD.bazel": LIBRARY,
    "rattle/library/core/BUILD.bazel": 'rattle_library(name = "core", uses_core = False)\n',
    "rattle/library/std/tests/fs/BUILD.bazel": library("//compiler/cli"),
    "rattle/compiler/cli/BUILD.bazel": library("//library/std", "//compiler/types:types"),
    "rattle/compiler/types/BUILD.bazel": library(":x"),
    "rattle/compiler/cli/rattle/BUILD.bazel": 'rattle_binary(name = "rattle", deps = ["//compiler/cli"] + select({}))\n',
    "rattle/compiler/cli/listing/BUILD.bazel": 'rattle_binary(name = "l", proved = False, deps = ["//compiler/types"])\n',
    "rattle/bazel/BUILD.bazel": 'logic(name = "small", libraries = {"//logic/sep": "A", "//logic/table": "T"})\n'
                              'logic(name = "logic", base = ":small", libraries = {"//logic/checker": "B"})\n'
                              'logic(name = "linux_logic", base = ":logic", libraries = {"//logic/host": "C"})\n',
    "rattle/compiler/BUILD.bazel": 'rattle_logic(name = "logic", libraries = {"//compiler/lemmas": "D"})\n',
    **{f"rattle/{it}/BUILD.bazel": LEMMAS for it in ("logic/sep", "logic/checker", "logic/host", "logic/sep/tests", "compiler/lemmas")},
    "rattle/logic/linux/table/model.lock": f"{SUM}  x86/A.antt\n",
    "rattle/compiler/backend/refinement/model/source/model.lock": f"{SUM}  x86/A.antt\n{SUM}  x86/B.antt\n",
}


def tree(files=None):
    files = FILES if files is None else files
    return L.Tree(files.get, lambda: list(files))


def run(crates, commit=HEAD, conclusion="success", scripts=MAIN):
    return {"display_title": f"prove {crates} at {commit}", "conclusion": conclusion, "head_sha": scripts, "id": 7}


JOBS = [{"name": "prove (library/std library/os)", "conclusion": "success"},
        {"name": "main / prove (compiler/typeck)", "conclusion": "success"},
        {"name": "prove (compiler/cli)", "conclusion": "failure"},
        {"name": "prove (compiler/types)", "conclusion": None},
        {"name": "every crate passed", "conclusion": None}]


class Needed(unittest.TestCase):
    def needs(self, *files):
        found, left_out = tree().needs(files)
        self.assertEqual(left_out, 0)
        return sorted(found)

    def test_a_rattle_file_needs_its_own_crate(self):
        self.assertEqual(self.needs("rattle/library/std/src/fs/mod.rt", "rattle/compiler/cli/rattle/proofs/A/B.antt",
                                    "rattle/compiler/cli/src/a.rs"),
                         ["compiler/cli", "compiler/cli/rattle", "library/std"])
        self.assertEqual(self.needs("rattle/compiler/types/BUILD.bazel"), ["compiler/types"])

    def test_antt_needs_the_proof_of_the_standard_library(self):
        for path in ("antt/crates/antt-values/src/read.rs", "antt/crates/antt-elab/prelude/Init.antt", "antt/lib/std/Nat.antt",
                     "antt/kernels/judge/src/lib.rs", "antt/kernels/proved/store/src/lib.rs", "antt/port/seplogic/src/A.antt",
                     "antt/Cargo.lock"):
            self.assertEqual(self.needs(path), ["library/std"], path)

    def test_what_no_proof_reads_needs_none(self):
        self.assertEqual(self.needs(
            "antt/crates/antt-values/tests/read.rs", "antt/docs/lib/a.md", "antt/port/cubical/src/A.antt", "stack/ui/src/lib.rs",
            "rattle/library/std/README.md", "rattle/library/std/tests/fs/src/main.rt", "rattle/library/std/tests/a.rt",
            "rattle/compiler/cli/listing/src/main.rt", "rattle/docs/a.rt", "rattle/logic/sep/tests/src/A.antt",
            "win-model/win-user/antt/A.antt", "x86-model/x86/C.antt"), [])

    def test_a_file_for_another_platform_is_read_by_no_proof(self):
        for name in ("os.windows.rt", "path/keys.windows.rt", "os.wasm.rt", "os.macos.rt"):
            self.assertEqual(self.needs(f"rattle/library/std/src/{name}"), [], name)
        self.assertEqual(self.needs("rattle/library/std/src/windows.rt"), ["library/std"])

    def test_a_third_party_file_belongs_to_the_crate_it_is_in(self):
        self.assertEqual(self.needs("rattle/library/third_party/rust/core/src/option.rt",
                                    "rattle/third_party/llvm/compiler/cli/src/a.rt"), ["compiler/cli", "library/core"])

    def test_a_shared_library_needs_a_crate_that_is_proved_with_it(self):
        for folder, stands in (("logic/sep", L.STD), ("logic/checker", L.STD), ("logic/host", L.WITH_ALL_LEMMAS),
                               ("compiler/lemmas", L.WITH_ALL_LEMMAS)):
            self.assertEqual(self.needs(f"rattle/{folder}/src/A.antt"), [stands], folder)

    def test_a_build_file_that_lists_what_proofs_read_needs_a_crate_too(self):
        self.assertEqual(self.needs("rattle/antt/BUILD.bazel"), [L.STD])
        self.assertEqual(self.needs("rattle/bazel/BUILD.bazel"), sorted([L.STD, L.WITH_ALL_LEMMAS]))
        self.assertEqual(self.needs("rattle/compiler/BUILD.bazel"), [L.WITH_ALL_LEMMAS])

    def test_the_model_of_x86_needs_the_crates_that_are_proved_with_it(self):
        self.assertEqual(self.needs("x86-model/x86/A.antt"), sorted([L.STD, L.WITH_ALL_LEMMAS]))
        self.assertEqual(self.needs("x86-model/x86/B.antt"), [L.WITH_ALL_LEMMAS])
        self.assertEqual(self.needs("rattle/logic/linux/table/model.lock"), [L.STD])


class Stated(unittest.TestCase):
    CODE = ["rattle/compiler/new/src/lib.rt"]

    def asked(self, build):
        files = {**FILES, "rattle/compiler/new/BUILD.bazel": build, self.CODE[0]: ""}
        return tree(files).needs(self.CODE)[0], tree(files).unstated(self.CODE)

    def test_a_crate_that_says_it_has_no_theorem_is_asked_for_nothing(self):
        for rule in ("rattle_library", "rattle_binary", "printing_test"):
            self.assertEqual(self.asked(f'{rule}(name = "new", proved = False)\n'), (set(), []), rule)

    def test_a_crate_that_does_not_say_so_is_asked_for_a_proof(self):
        for build in (LIBRARY, 'rattle_binary(name = "new", proved = OPEN)\n', 'rattle_library(name = "new", unproved = ["a"])\n'):
            self.assertEqual(self.asked(build), ({"compiler/new"}, []), build)

    def test_a_crate_by_an_unknown_rule_or_none_is_unstated(self):
        for build in ("", 'my_crate(name = "new")\n', LEMMAS):
            self.assertEqual(self.asked(build), (set(), ["compiler/new"]), build)

    def test_a_folder_without_code_and_one_that_ships_nothing_are_not_asked(self):
        self.assertEqual(tree().unstated(["rattle/compiler/BUILD.bazel", "rattle/compiler/lemmas/src/A.antt", "rattle/logic/sep/src/A.antt",
                                          "rattle/library/std/tests/fs/src/main.rt", "README.md"]), [])


class Dropped(unittest.TestCase):
    AT = "rattle/compiler/types/"
    OLD = {**FILES, f"{AT}src/lib.rt": "", f"{AT}specs/A.antt": ""}
    UNPROVED = 'rattle_library(name = "x", proved = False)\n'

    def dropped(self, new, moves=None, old=OLD):
        files = [path for path in old.keys() | new.keys() if old.get(path) != new.get(path)]
        return L.dropped(tree(old), tree(new), files, lambda: moves or {})

    def without(self, *paths):
        return {path: text for path, text in self.OLD.items() if path not in paths}

    def test_a_crate_that_loses_its_theorem_is_dropped(self):
        for build in (self.UNPROVED, LEMMAS, ""):
            self.assertEqual(self.dropped({**self.OLD, f"{self.AT}BUILD.bazel": build}), ["compiler/types"], build)
        self.assertEqual(self.dropped(self.without(f"{self.AT}BUILD.bazel")), ["compiler/types"])

    def test_a_crate_that_keeps_it_or_never_had_one_is_not(self):
        listing = "rattle/compiler/cli/listing/BUILD.bazel"
        self.assertEqual(self.dropped({**self.OLD, f"{self.AT}BUILD.bazel": LIBRARY, f"{self.AT}src/lib.rt": "new"}), [])
        self.assertEqual(self.dropped({**self.OLD, "rattle/compiler/new/BUILD.bazel": self.UNPROVED}), [])
        self.assertEqual(self.dropped(self.without(listing)), [])

    def test_a_proof_moves_along_with_its_folder(self):
        gone = [path for path in self.OLD if path.startswith(self.AT)]
        to = {path: path.replace("types", "kinds") for path in gone}
        new = {**self.without(*gone), **{it: self.OLD[path] for path, it in to.items()}}
        self.assertEqual(self.dropped(new, to), [])
        # Its code goes to a crate without a theorem, a file of it is gone, or all of it.
        self.assertEqual(self.dropped({**new, "rattle/compiler/kinds/BUILD.bazel": self.UNPROVED}, to), ["compiler/types"])
        self.assertEqual(self.dropped(new, {**to, f"{self.AT}specs/A.antt": None}), ["compiler/types"])
        self.assertEqual(self.dropped(self.without(*gone), dict.fromkeys(gone)), ["compiler/types"])

    def test_a_crate_is_named_by_its_own_folder(self):
        for text in ("compiler/types", "`compiler/types`: why", "of rattle/compiler/types.", "(//compiler/types)", "compiler/types/"):
            self.assertTrue(L.is_named("compiler/types", text), text)
        for text in ("", "types", "compiler/types/inner", "compiler/types2", "compiler/types-x", "other/compiler/types"):
            self.assertFalse(L.is_named("compiler/types", text), text)

    def test_git_says_where_a_file_went(self):
        said = "R100\0rattle/a\0rattle/b\0D\0rattle/c\0R062\0rattle/d\0rattle/e\0"
        with mock.patch.object(L, "git", lambda *args: subprocess.CompletedProcess(args, 0, said, "")):
            self.assertEqual(L.moves(OLD, MERGED), {"rattle/a": "rattle/b", "rattle/c": None, "rattle/d": "rattle/e"})


class Users(unittest.TestCase):
    def test_a_changed_contract_needs_the_crates_that_use_it(self):
        for path in ("specs/A.antt", "lemmas/A.antt", "proofs/Impls.antt", "proofs/Impls/A.antt"):
            self.assertEqual(tree().needs([f"rattle/compiler/types/{path}"]), ({"compiler/types", "compiler/cli"}, 0), path)

    def test_a_changed_body_or_proof_needs_no_user(self):
        for path in ("src/a.rt", "proofs/A.antt", "proofs/ImplsOf.antt", "BUILD.bazel"):
            self.assertEqual(tree().needs([f"rattle/compiler/types/{path}"]), ({"compiler/types"}, 0), path)

    def test_contracts_of_the_standard_library_are_read_all_the_way_down(self):
        self.assertEqual(tree().crates["compiler/cli"], {"library/core", "library/os", "library/std", "compiler/types"})
        self.assertEqual(tree().crates["compiler/cli/rattle"], {"library/core", "compiler/cli"})
        self.assertEqual(tree().crates["library/core"], set())

    def test_too_many_users_are_counted_and_left_for_the_night(self):
        many = {**FILES, **{f"rattle/compiler/u{i}/BUILD.bazel": library("//compiler/types") for i in range(L.MOST_USERS)}}
        changed = ["rattle/compiler/types/specs/A.antt"]
        self.assertEqual(tree(many).needs(changed), ({"compiler/types"}, L.MOST_USERS + 1))
        del many["rattle/compiler/u0/BUILD.bazel"]
        self.assertEqual(len(tree(many).needs(changed)[0]), L.MOST_USERS + 1)


def text_of(path):
    file = L.ROOT / path
    return file.read_text() if file.is_file() else None


class RealTree(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        rattle = L.ROOT / "rattle"
        cls.paths = [p.relative_to(L.ROOT).as_posix() for top in ("antt", "bazel", "compiler", "library", "logic", "third_party")
                     for p in (rattle / top).rglob("*") if p.is_file()]
        cls.tree = L.Tree(text_of, lambda: cls.paths)

    def reached(self):
        """The folders of all libraries and crates that a proof reads: whatever the build files name, from the crates down."""
        found, waiting = set(), list(self.tree.crates)
        while waiting:
            folder = waiting.pop()
            if folder in found:
                continue
            found.add(folder)
            for rule, arguments in L.declared(text_of(f"rattle/{folder}/BUILD.bazel") or ""):
                crate = rule in L.CRATE_RULES | L.LEMMA_RULES
                if crate and "tests" not in folder.split("/") and L.value(arguments, "proved") is not False:
                    for name in ("deps", "logic"):
                        waiting += L.folders(arguments.get(name))
                    if logic := L.value(arguments, "logic"):
                        waiting += self.libraries(*logic.removeprefix("//").split(":"))
        return found | self.libraries("bazel", "linux_logic")

    def libraries(self, folder, name):
        """All that the rule for a logic names, and the logics that it stands on."""
        found, base = set(), {"rattle_logic": ("bazel", "linux_logic")}
        for rule, arguments in L.declared(text_of(f"rattle/{folder}/BUILD.bazel") or ""):
            if rule in ("logic", "rattle_logic") and L.value(arguments, "name") == name:
                found |= L.folders(arguments["libraries"])
                below = L.value(arguments, "base")
                if below or rule in base:
                    found |= self.libraries(folder, below[1:]) if below else self.libraries(*base[rule])
        return found

    def test_every_file_that_a_proof_reads_has_an_answer(self):
        reached, silent, seen = self.reached(), [], set()
        self.assertLess({"library/std", "logic/checker", "logic/linux/host", "compiler/lemmas", "antt"}, reached)
        for path in self.paths:
            package = self.tree.package(path)
            if package and package[0] in reached and L.READ.fullmatch(package[1]) and not L.OTHER_PLATFORM.search(path):
                seen.add(package[0])
                if not self.tree.needs([path])[0]:
                    silent.append(path)
        self.assertEqual(silent, [])
        self.assertGreater(len(seen), len(self.tree.crates))

    def test_every_crate_says_whether_it_has_a_theorem(self):
        self.assertEqual(self.tree.unstated(self.paths), [])

    def test_antts_own_libraries_and_crates_have_an_answer(self):
        folders = [f"antt/{call['folder'].value}/src/A.antt" for rule, call in L.declared(text_of("rattle/antt/BUILD.bazel"))
                   if rule == "antt_own_library" and call["name"].value != "std"]
        build = text_of("rattle/bazel/antt.BUILD.bazel")
        crates = re.search(r"(?s)^LIBRARIES = (\{.*?^\})", build, re.M)[1]
        other = ast.literal_eval(re.search(r"(?s)for crate in LIBRARIES\} \| (\{.*?^\})", build, re.M)[1])
        folders += [f"antt/{other.get(it, f'crates/antt-{it}')}/{part}" for it in ast.literal_eval(crates)
                    for part in ("src/a.rs", "prelude/A.antt", "modules/A.antt")]
        self.assertGreater(len(folders), 60)
        self.assertEqual([it for it in folders if self.tree.shared(it) != {L.STD}], [])

    def test_each_model_that_a_proof_reads_has_an_answer(self):
        for lock, crate in L.MODEL_LOCKS.items():
            files = [line.split("  ")[1] for line in text_of(lock).splitlines()]
            self.assertGreater(len(files), 10)
            for file in files:
                self.assertIn(crate, self.tree.shared(f"x86-model/{file}"))
        # Whatever else copies files of a model into the build would need a line in MODEL_LOCKS.
        copied = {f"{path.rpartition('/')[0]}/{lock}" for path in self.paths if path.endswith(".bzl")
                  for lock in re.findall(r'copy_model\(rctx, Label\(":([^"]+)"\)', text_of(path))}
        self.assertEqual(copied, set(L.MODEL_LOCKS))
        for path in self.paths:
            if path.endswith((".bzl", "/BUILD.bazel")):
                self.assertNotRegex(text_of(path), r"(win|arm64|ptx)-model", path)

    def test_each_stand_in_is_proved_with_what_it_stands_for(self):
        for crate, logic in ((L.STD, None), (L.WITH_ALL_LEMMAS, "//compiler:logic")):
            self.assertEqual(L.value(self.tree.crate(crate), "logic"), logic)
        for library, crate in self.tree.lemmas.items():
            logic = ("bazel", "logic") if crate == L.STD else ("compiler", "logic")
            self.assertIn(library, self.libraries(*logic))

    def test_the_reference_says_which_platforms_have_files_of_their_own_and_that_no_proof_reads_them(self):
        others = {L.OTHER_PLATFORM.search(it)[0] for it in self.paths if L.OTHER_PLATFORM.search(it)}
        self.assertEqual(others, {".wasm.rt", ".windows.rt"})
        said = text_of("rattle/docs/REFERENCE.md")
        self.assertIn("For Linux a `.windows.rt` file is never read. For WebAssembly the same holds of `NAME.wasm.rt`, and each target "
                      "reads only its own files.", said)
        self.assertIn("A step that makes or checks a proof refuses both targets", said)

    def test_prove_crates_can_take_every_crate(self):
        self.assertLess({"library/std", "library/core", "compiler/cli", "compiler/cli/rattle", "compiler/typeck"},
                        set(self.tree.crates))
        prove_crates.machines(" ".join(self.tree.crates))
        for crate in self.tree.crates:
            names = [rule for rule, _ in L.declared(text_of(f"rattle/{crate}/BUILD.bazel")) if rule in L.CRATE_RULES]
            self.assertEqual(len(names), 1, crate)

    def test_the_title_is_the_run_name_of_the_workflow(self):
        text = (L.ROOT / ".github/workflows/prove-crates.yml").read_text()
        name = re.search(r"^run-name: (.*)$", text, re.M)[1]
        title = name.replace("${{ inputs.crates }}", "a/b c, d").replace("${{ inputs.commit }}", HEAD)
        self.assertEqual(L.TITLE.fullmatch(title).groups(), ("a/b c, d", HEAD))


class Runs(unittest.TestCase):
    def passed(self, *runs, heads=(HEAD,), jobs=()):
        def ask(path):
            return [{"workflow_runs": list(runs)} if "/runs?" in path else {"jobs": list(jobs)}]
        return L.passed("o/r", L.by_hand("o/r", MAIN.__eq__, ask), heads, ask)

    def test_runs_that_passed_at_the_commit_add_up(self):
        self.assertEqual(self.passed(run("library/std"), run("compiler/cli compiler/cli/rattle,compiler/typeck, library/os")),
                         {"library/std", "compiler/cli", "compiler/cli/rattle", "compiler/typeck", "library/os"})

    def test_a_run_of_another_commit_does_not_count(self):
        self.assertEqual(self.passed(run("library/std", OLD)), set())
        self.assertEqual(self.passed(run("library/std", OLD), heads=(HEAD, OLD)), {"library/std"})

    def test_a_run_that_did_not_pass_does_not_count(self):
        for conclusion in (None, "failure", "cancelled", "skipped"):
            self.assertEqual(self.passed(run("library/std", conclusion=conclusion)), set(), conclusion)

    def test_a_machine_that_passed_counts_before_its_run_has_ended_and_when_another_failed(self):
        for conclusion in (None, "failure", "cancelled"):
            self.assertEqual(self.passed(run("all of them", conclusion=conclusion), jobs=JOBS),
                             {"library/std", "library/os", "compiler/typeck"}, conclusion)

    def beside(self, library, *runs, heads=(HEAD,)):
        """What passed when the machine of the library in run 7 ended so, and that of compiler/cli is green."""
        jobs = [{"name": "prove (library/core library/std)", "conclusion": library}, {"name": "prove (compiler/cli)", "conclusion": "success"},
                {"name": "prove (library/os)", "conclusion": "success"}]
        return self.passed(run("compiler/cli, library/os", conclusion=None), *runs, heads=heads, jobs=jobs)

    def test_a_crate_of_the_compiler_counts_only_with_the_library_that_it_rests_on(self):
        for library in (None, "failure", "cancelled"):
            self.assertEqual(self.beside(library), {"library/os"}, library)
        self.assertEqual(self.beside("success"), {"library/core", "library/std", "library/os", "compiler/cli"})

    def test_the_library_may_have_passed_in_another_run_that_counts(self):
        both = run("library/core library/std", OLD)
        self.assertEqual(self.beside("failure", both), {"library/os"})
        self.assertEqual(self.beside("failure", both, heads=(HEAD, OLD)), {"library/core", "library/std", "library/os", "compiler/cli"})
        self.assertEqual(self.beside("failure", run("library/std")), {"library/std", "library/os"})

    def test_the_library_may_be_split_between_two_machines(self):
        for core, std, counts in (("success", "success", True), ("success", "failure", False), ("failure", "success", False)):
            jobs = [{"name": "prove (library/core)", "conclusion": core}, {"name": "prove (library/std compiler/cli)", "conclusion": std},
                    {"name": "prove (compiler/types)", "conclusion": "success"}]
            found = self.passed(run("all", conclusion="failure"), jobs=jobs)
            self.assertEqual("compiler/types" in found, counts, (core, std))

    def test_a_run_without_a_machine_for_the_library_checks_it_beside_every_crate(self):
        for other in ("library/std library/os", "compiler/types"):
            jobs = [{"name": f"prove ({other})", "conclusion": "failure"}, {"name": "prove (compiler/cli)", "conclusion": "success"}]
            self.assertEqual(self.passed(run("all", conclusion="failure"), jobs=jobs), {"compiler/cli"})

    def test_a_run_that_passed_also_proved_what_its_title_does_not_name(self):
        jobs = [{"name": "prove (library/core library/std)", "conclusion": "success"}]
        self.assertEqual(self.passed(run("compiler/cli"), jobs=jobs), {"library/core", "library/std", "compiler/cli"})

    def test_a_machine_that_did_not_pass_all_of_its_crates_is_red(self):
        with mock.patch.object(prove_crates, "prove", lambda *_: {"a": {"state": prove_crates.PASSED, "seconds": 1, "why": ""},
                                                                  "b": {"state": prove_crates.NOT_RUN, "seconds": 0, "why": ""}}), \
                mock.patch.dict("os.environ", COMMIT=HEAD, CRATES="a b"), tempfile.TemporaryDirectory() as folder, \
                contextlib.redirect_stdout(io.StringIO()):
            Path(folder, "rattle").mkdir()
            self.assertEqual(prove_crates.main(["prove", folder, folder, "320", f"{folder}/proved.json"]), 1)

    def test_a_run_with_scripts_that_are_not_mains_does_not_count(self):
        self.assertEqual(self.passed(run("library/std", scripts=OTHER)), set())

    def test_only_runs_of_the_last_days_are_asked_for(self):
        asked = []
        L.by_hand("o/r", MAIN.__eq__, lambda path: asked.append(path) or [], dt.date(2026, 12, 24))
        self.assertEqual(asked, ["repos/o/r/actions/workflows/prove-crates.yml/runs"
                                 "?created=%3E%3D2026-11-24&per_page=100"])


class Verdict(unittest.TestCase):
    FILES = ["rattle/library/std/src/fs.rt", "rattle/compiler/cli/src/lib.rt"]

    def judged(self, runs, files=None, ask=None, own=None, fork=False, tree=None, jobs=(), old=None, soundness=""):
        """own: what the one commit since OLD changed, or None when there is none. old: the tree of main, if another."""
        tree = tree or FILES

        def git(*args):
            text = (old or tree if args[1].startswith(MAIN) else tree).get(args[1].partition(":")[2]) if args[0] == "show" else ""
            if args[0] == "ls-tree":
                text = "\0".join(tree)
            if args[0] == "diff":
                text = "" if "--name-status" in args else None if own is None else "\0".join(own)
            if args[0] == "branch" and not fork:
                text = "  origin/x\n"
            fine = args[2] == MAIN if args[0] == "merge-base" else text is not None
            return subprocess.CompletedProcess(args, 0 if fine else 1, text or "", "")

        def answer(path):
            if "/runs?" in path:
                return [{"workflow_runs": runs}]
            if "/jobs?" in path:
                return [{"jobs": list(jobs)}]
            return [{"tree": {"sha": "t"}, "parents": [{"sha": OLD}] if path.endswith(HEAD) else []}]
        with mock.patch.object(L, "git", git), contextlib.redirect_stdout(io.StringIO()) as out:
            code = L.main("o/r", "main", MAIN, HEAD, MERGED, self.FILES if files is None else files, soundness, ask or answer)
        return code, out.getvalue()

    def test_proved_code_waits_for_every_crates_run(self):
        self.assertEqual(self.judged([run("library/std, compiler/cli")])[0], 0)
        code, out = self.judged([run("compiler/cli")])
        self.assertEqual(code, 1)
        self.assertIn(f'%0A  gh workflow run prove-crates.yml -R o/r -f commit={HEAD} -f crates="library/std"\n', out)

    def test_a_crate_without_a_theorem_lands_only_if_it_says_so(self):
        code = "rattle/compiler/new/src/lib.rt"

        def judged(build):
            return self.judged([], files=[code], tree={**FILES, "rattle/compiler/new/BUILD.bazel": build, code: ""})
        self.assertEqual(judged('rattle_library(name = "new", proved = False)\n'), (0, ""))
        for build, crate in ((LIBRARY, "This changes what compiler/new proves"), ("", "rattle/compiler/new has code")):
            status, out = judged(build)
            self.assertEqual(status, 1)
            self.assertIn(crate, out)
            self.assertIn("`proved = False`", out)

    def test_a_dropped_proof_lands_only_if_the_soundness_section_names_its_crate(self):
        build = "rattle/compiler/types/BUILD.bazel"

        def judged(soundness):
            return self.judged([], files=[build], old=FILES, soundness=soundness,
                               tree={**FILES, build: 'rattle_library(name = "x", proved = False)\n'})
        self.assertEqual(judged("`compiler/types` has no theorem for a while, because its model changes."), (0, ""))
        for soundness in ("", "Nothing to say.", "compiler/types/inner"):
            code, out = judged(soundness)
            self.assertEqual(code, 1, soundness)
            self.assertIn("This drops the proof of compiler/types", out)
            self.assertIn("name the crate there by its folder, `compiler/types`", out)

    def test_a_theorem_that_failed_holds_the_landing(self):
        for conclusion, code in (("failure", 1), ("success", 0)):
            jobs = [{"name": "prove (compiler/cli)", "conclusion": conclusion}]
            self.assertEqual(self.judged([run("compiler/cli", conclusion="failure")], files=self.FILES[1:], jobs=jobs)[0], code)

    def test_a_proof_from_before_a_commit_that_no_proof_reads_counts(self):
        runs = [run("library/std", OLD), run("compiler/cli")]
        self.assertEqual(self.judged(runs)[0], 1)
        self.assertEqual(self.judged(runs, own=["rattle/tests/a.rt", "README.md", "rattle/library/std/tests/fs/src/main.rt"])[0], 0)

    def test_a_proof_from_before_a_commit_that_a_proof_reads_does_not_count(self):
        runs = [run("library/std", OLD), run("compiler/cli")]
        for path in ("rattle/library/std/proofs/A.antt", "rattle/logic/sep/src/A.antt", "antt/lib/A.antt", "x86-model/x86/B.antt"):
            self.assertEqual(self.judged(runs, own=["README.md", path])[0], 1, path)

    def test_a_change_without_proofs_asks_github_nothing(self):
        def ask(path):
            raise AssertionError(path)
        self.assertEqual(self.judged([], ["stack/ui/src/lib.rs"], ask=ask)[0], 0)

    def test_runs_that_cannot_be_read_hold_the_landing(self):
        def ask(path):
            raise subprocess.CalledProcessError(1, "gh")
        self.assertEqual(self.judged([], ask=ask)[0], 2)

    def test_users_that_are_left_for_the_night_are_named_in_the_verdict(self):
        with mock.patch.object(L, "MOST_USERS", 0):
            code, out = self.judged([run("compiler/types")], ["rattle/compiler/types/specs/A.antt"])
        self.assertEqual(code, 0)
        self.assertIn("1 more crates use the contracts that this changes", out)

    def test_the_command_is_one_that_the_workflow_takes(self):
        crates = [f"compiler/c{i}" for i in range(9)]
        command, = L.commands(crates, HEAD, MAIN, "o/r", False)
        groups = prove_crates.machines(re.search(r'crates="(.*)"', command)[1])
        self.assertEqual(len(groups), L.MACHINES)
        self.assertEqual(sorted(it for group in groups for it in group), crates)

    def test_crates_too_long_for_one_run_are_split_between_runs(self):
        crates = [f"compiler/backend/passes/number-{i}/executable" for i in range(25)]
        text = (L.ROOT / ".github/workflows/prove-crates.yml").read_text()
        group = re.search(r"^concurrency:\n  group: (.*)$", text, re.M)[1]
        found = []
        for command in L.commands(crates, HEAD, MAIN, "o/r", False):
            asked = re.search(r'crates="(.*)"', command)[1]
            name = group.replace("${{ inputs.commit }}", HEAD).replace("${{ inputs.crates }}", asked)
            self.assertNotIn("${{", name)
            self.assertLessEqual(len(name), 400)  # GitHub's limit
            found += [it for machine in prove_crates.machines(asked) for it in machine]
        self.assertEqual(sorted(found), sorted(crates))

    def test_a_forks_commit_gets_commands_that_do_not_run_on_main(self):
        out = self.judged([], fork=True)[1]
        lines = out.strip().split("%0A  ")[1:]
        self.assertEqual(len(lines), 3)
        made, start, gone = lines
        self.assertEqual(made, f"gh api repos/o/r/git/refs -f ref=refs/heads/prove-{HEAD[:9]} -f sha={MAIN}")
        self.assertTrue(start.startswith("gh workflow run prove-crates.yml -R o/r ") and start.endswith(f" --ref prove-{HEAD[:9]}"))
        self.assertTrue(gone.startswith(f"gh api -X DELETE repos/o/r/git/refs/heads/prove-{HEAD[:9]} "))
        self.assertIn("nothing that the author has to do", out)
        self.assertNotIn("--ref", self.judged([])[1])


class Night(unittest.TestCase):
    ALL = {"library/std", "library/os", "library/core", "compiler/cli", "compiler/types", "compiler/cli/rattle"}

    def due(self, changed, *proved):
        return L.due(tree(), proved or [("1", OLD, self.ALL)], {OLD: changed, HEAD: []}.get)

    def test_a_crate_is_due_when_its_own_or_a_used_contract_changed(self):
        self.assertEqual(self.due([]), [])
        self.assertEqual(self.due(["README.md"]), [])
        self.assertEqual(self.due(["rattle/compiler/types/src/a.rt"]), ["compiler/types"])
        self.assertEqual(self.due(["rattle/compiler/types/specs/A.antt"]), ["compiler/cli", "compiler/types"])
        self.assertEqual(self.due(["rattle/library/os/specs/A.antt"]), ["compiler/cli", "library/os", "library/std"])

    def test_all_are_due_when_what_they_share_changed(self):
        self.assertEqual(set(self.due(["antt/lib/A.antt"])), self.ALL)

    def test_a_crate_that_passed_since_is_not_due(self):
        later = ("2", HEAD, {"compiler/types"})
        for proved in ([("1", OLD, self.ALL), later], [later, ("1", OLD, self.ALL)]):
            self.assertEqual(self.due(["rattle/compiler/types/specs/A.antt"], *proved), ["compiler/cli"])

    def test_a_crate_that_never_passed_or_at_an_unknown_commit_is_due(self):
        self.assertEqual(self.due([], ("1", OLD, self.ALL - {"library/os"})), ["library/os"])
        self.assertEqual(set(self.due(None)), self.ALL)

    def test_its_own_changes_come_first_and_then_the_longest_wait(self):
        proved = [("3", OLD, {"compiler/cli"}), ("2", OLD, {"library/os", "compiler/types"}), ("1", OLD, {"library/std"})]
        self.assertEqual(self.due(["antt/lib/A.antt", "rattle/compiler/types/src/a.rt"], *proved),
                         ["compiler/types", "compiler/cli/rattle", "library/core", "library/std", "library/os", "compiler/cli"])

    def test_tonight_knows_what_passed_by_hand_and_on_a_night(self):
        def ask(path):
            if "/jobs?" in path:
                return [{"jobs": JOBS}]
            found = run("compiler/cli") if "prove-crates.yml" in path else run("")
            return [{"workflow_runs": [{**found, "created_at": "2026-12-24T01:00:00Z"}]}]
        with mock.patch.object(L, "tree_of", lambda _: tree()), mock.patch.object(L, "differ", lambda *_: []), \
                mock.patch.object(L, "from_base", lambda _: MAIN.__eq__), contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(L.tonight("o/r", ask), "compiler/cli/rattle, compiler/types, library/core")

    def test_the_workflow_proves_what_is_due_with_the_same_jobs(self):
        night = (L.ROOT / ".github/workflows/prove-main.yml").read_text()
        self.assertIn('landing_proofs.py due "$GH_REPO" >> "$GITHUB_OUTPUT"', night)
        self.assertRegex(night, r"uses: \./\.github/workflows/prove-crates\.yml\n(?:    .*\n)*?      commit: \$\{\{ github\.sha \}\}\n"
                                r"      crates: \$\{\{ needs\.due\.outputs\.crates \}\}\n")
        name = re.search(r"^    name: (prove .*)$", (L.ROOT / ".github/workflows/prove-crates.yml").read_text(), re.M)[1]
        shown = "main / " + name.replace("${{ matrix.group.crates }}", "library/os library/std")
        self.assertEqual(L.JOB.fullmatch(shown)[1], "library/os library/std")

    def test_one_night_takes_no_more_than_prove_crates_does(self):
        self.assertLessEqual(L.NIGHTLY, prove_crates.MOST_MACHINES)
        groups = prove_crates.machines(L.machines([f"compiler/c{i}" for i in range(L.NIGHTLY * L.IN_A_GROUP)], L.NIGHTLY))
        self.assertEqual({len(it) for it in groups}, {L.IN_A_GROUP})
        self.assertEqual(L.machines([], L.NIGHTLY), "")


if __name__ == "__main__":
    unittest.main()
