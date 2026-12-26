# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Tests for `cargo rattle install`, `install --list` and `uninstall`.

No test runs the real Bazel, the Rattle compiler or the network. `run_bazel` is replaced by a
fake that answers `query`, `build` and `info bazel-bin` as Bazel does and writes the program
where `bazel-bin` says it is; `urlopen`, `urlretrieve` and `socket.create_connection` are
blocked. Each test uses folders of its own as the module and as the install root.

Run: python3 -m unittest discover -s tests -v
"""

import json
import os
import socket
import tempfile
import unittest
import urllib.request
from pathlib import Path
from unittest import mock

from test_cargo_rattle import _cwd, cargo_rattle, run_cargo_rattle


def no_network(*_args, **_kwargs):
    raise AssertionError("install opened a connection")


class FakeBazel:
    """Answers `query`, `build` and `info` as Bazel would, and keeps the calls."""

    def __init__(self, folder, listed=("//:demo",), build_status=0, content=b"ELF demo 1\n",
                 info_status=0, make=True):
        self.out = Path(folder) / "bazel-bin"
        self.listed, self.build_status, self.content = list(listed), build_status, content
        self.info_status, self.make = info_status, make
        self.calls = []

    def __call__(self, args, cwd, capture=False):
        self.calls.append((list(args), Path(cwd), capture))
        if args[0] == "query":
            return 0, "\n".join(self.listed) + "\n"
        if args[0] == "info":
            return self.info_status, (str(self.out) + "\n") if self.info_status == 0 else ""
        if args[0] == "build":
            label = args[args.index("--") + 1]
            package, _, name = label[2:].partition(":")
            if self.build_status == 0 and self.make:
                target = self.out / package / name
                target.parent.mkdir(parents=True, exist_ok=True)
                if target.exists() or target.is_symlink():
                    os.chmod(target, 0o644)
                    target.unlink()  # Bazel replaces its read-only outputs
                target.write_bytes(self.content)
                os.chmod(target, 0o444)  # Bazel's outputs are read-only
            return self.build_status, ""
        raise AssertionError(args)

    def verbs(self):
        return [call[0][0] for call in self.calls]


class Case(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.addCleanup(self._dir.cleanup)
        base = Path(self._dir.name).resolve()
        self.module = base / "module"
        self.module.mkdir()
        (self.module / "MODULE.bazel").write_text('module(name = "demo")\n')
        (self.module / "Rattle.json").write_text(
            json.dumps({"name": "demo", "version": "0.2.0", "crates": {}}))
        self.root = base / "root"
        self._run_bazel = cargo_rattle.run_bazel
        self.addCleanup(setattr, cargo_rattle, "run_bazel", self._run_bazel)
        patches = [mock.patch.object(urllib.request, "urlopen", no_network),
                   mock.patch.object(urllib.request, "urlretrieve", no_network),
                   mock.patch.object(socket, "create_connection", no_network),
                   mock.patch.dict(os.environ, {"PATH": os.environ.get("PATH", "")})]
        for p in patches:
            p.start()
            self.addCleanup(p.stop)
        for key in ("CARGO_INSTALL_ROOT", "CARGO_HOME"):
            os.environ.pop(key, None)

    def fake(self, **kwargs):
        fake = FakeBazel(self._dir.name, **kwargs)
        cargo_rattle.run_bazel = fake
        return fake

    def install(self, *argv, code=0, root=True, cwd=None):
        extra = ["--root", str(self.root)] if root else []
        with _cwd(cwd or self.module):
            got, out, err = run_cargo_rattle("install", "--path", str(self.module), *extra, *argv)
        self.assertEqual(got, code, out + err)
        return out, err

    def run_cmd(self, *argv, code=0):
        got, out, err = run_cargo_rattle(*argv)
        self.assertEqual(got, code, out + err)
        return out, err

    def record(self):
        return json.loads((self.root / ".rattle-install.json").read_text())["installs"]

    def installed(self, name="demo"):
        return self.root / "bin" / name


class Install(Case):
    def test_builds_the_one_program_and_copies_the_file(self):
        fake = self.fake()
        out, _ = self.install()
        self.assertEqual(self.installed().read_bytes(), b"ELF demo 1\n")
        self.assertEqual(fake.verbs(), ["query", "build", "info"])
        self.assertIn("installed demo", out)

    def test_the_copy_can_run_and_is_not_read_only(self):
        self.fake()
        self.install()
        mode = self.installed().stat().st_mode & 0o777
        if os.name != "nt":
            self.assertEqual(mode, 0o755)
        else:
            self.assertTrue(mode & 0o200)

    def test_the_build_runs_in_the_module_on_exactly_the_label(self):
        fake = self.fake(listed=["//app/cli:tool"])
        self.install()
        args, cwd, _ = fake.calls[1]
        self.assertEqual(args, ["build", "--", "//app/cli:tool"])
        self.assertEqual(cwd, self.module)
        self.assertEqual(self.installed("tool").read_bytes(), b"ELF demo 1\n")

    def test_the_query_leaves_out_manual_targets(self):
        fake = self.fake()
        self.install()
        args = fake.calls[0][0]
        self.assertEqual(args[:2], ["query", "--output=label"])
        self.assertIn('kind("_binary rule", //...)', args[2])
        self.assertIn('attr(tags, "manual", //...)', args[2])

    def test_the_record_names_package_version_path_and_label(self):
        self.fake()
        self.install()
        self.assertEqual(self.record(), {"demo": {
            "package": "demo", "version": "0.2.0", "path": str(self.module),
            "label": "//:demo"}})

    def test_a_module_without_a_manifest_is_recorded_without_a_version(self):
        (self.module / "Rattle.json").unlink()
        self.fake()
        self.install()
        self.assertIsNone(self.record()["demo"]["version"])
        self.assertIsNone(self.record()["demo"]["package"])

    def test_arguments_after_two_dashes_go_to_build_and_info(self):
        fake = self.fake()
        self.install("--", "-c", "opt", "--define", "x=y")
        self.assertEqual(fake.calls[1][0], ["build", "-c", "opt", "--define", "x=y", "--",
                                            "//:demo"])
        self.assertEqual(fake.calls[2][0], ["info", "-c", "opt", "--define", "x=y", "bazel-bin"])

    def test_it_makes_bin_when_it_is_missing(self):
        self.fake()
        self.assertFalse(self.root.exists())
        self.install()
        self.assertTrue((self.root / "bin").is_dir())

    def test_the_installed_file_is_a_copy_not_a_link(self):
        self.fake()
        self.install()
        self.assertFalse(self.installed().is_symlink())
        built = Path(self._dir.name) / "bazel-bin" / "demo"
        os.chmod(built, 0o644)
        built.unlink()  # Bazel's next build replaces its output; the installed copy stays
        self.assertEqual(self.installed().read_bytes(), b"ELF demo 1\n")

    def test_no_temporary_file_stays_behind(self):
        self.fake()
        self.install()
        self.assertEqual(sorted(p.name for p in (self.root / "bin").iterdir()), ["demo"])
        self.assertEqual(sorted(p.name for p in self.root.iterdir()),
                         [".rattle-install.json", "bin"])


class Choose(Case):
    def test_several_programs_are_refused_and_listed(self):
        fake = self.fake(listed=["//a:one", "//b:two"])
        _, err = self.install(code=1)
        self.assertIn("//a:one", err)
        self.assertIn("//b:two", err)
        self.assertIn("--bin NAME", err)
        self.assertNotIn("build", fake.verbs())

    def test_bin_picks_by_target_name(self):
        fake = self.fake(listed=["//a:one", "//b:two"])
        self.install("--bin", "two")
        self.assertEqual(fake.calls[1][0][-1], "//b:two")

    def test_bin_with_a_name_of_two_packages_is_refused(self):
        self.fake(listed=["//a:tool", "//b:tool"])
        _, err = self.install("--bin", "tool", code=1)
        self.assertIn("2 programs named", err)

    def test_bin_that_matches_nothing_is_refused(self):
        fake = self.fake()
        _, err = self.install("--bin", "other", code=1)
        self.assertIn('no program named "other"', err)
        self.assertNotIn("build", fake.verbs())

    def test_a_module_without_a_program_is_refused_with_what_to_add(self):
        self.fake(listed=[])
        _, err = self.install(code=1)
        self.assertIn("`rattle_binary`", err)

    def test_the_harness_of_a_test_is_not_a_program(self):
        fake = self.fake(listed=["//:demo", "//:demo_test_harness", "//:demo_test_io_harness"])
        self.install()
        self.assertEqual(fake.calls[1][0][-1], "//:demo")

    def test_a_label_is_built_without_a_query(self):
        fake = self.fake(listed=[])
        self.install("--bin", "//tools:hidden")
        self.assertEqual(fake.verbs(), ["build", "info"])
        self.assertEqual(fake.calls[0][0][-1], "//tools:hidden")
        self.assertTrue(self.installed("hidden").is_file())

    def test_a_name_that_cannot_be_a_file_is_refused(self):
        self.fake(listed=["//:.hidden"])
        _, err = self.install(code=1)
        self.assertIn("cannot be a file of bin/", err)
        self.assertFalse(self.root.exists())

    def test_a_label_with_a_path_in_its_name_is_refused(self):
        self.fake()
        self.install("--bin", "//:../evil", code=1)
        self.assertFalse((self.root.parent / "evil").exists())

    def test_a_folder_without_module_bazel_is_refused(self):
        fake = self.fake()
        (self.module / "MODULE.bazel").unlink()
        _, err = self.install(code=1)
        self.assertIn("has no MODULE.bazel", err)
        self.assertEqual(fake.calls, [])


class Force(Case):
    def test_a_second_install_is_refused_and_changes_nothing(self):
        self.fake()
        self.install()
        self.fake(content=b"ELF demo 2\n")
        _, err = self.install(code=1)
        self.assertIn("already installed", err)
        self.assertIn("--force", err)
        self.assertEqual(self.installed().read_bytes(), b"ELF demo 1\n")

    def test_the_refusal_comes_before_any_build(self):
        self.fake()
        self.install()
        fake = self.fake()
        self.install(code=1)
        self.assertNotIn("build", fake.verbs())

    def test_force_replaces_the_program_and_the_record(self):
        self.fake()
        self.install()
        self.fake(content=b"ELF demo 2\n")
        self.install("--force")
        self.assertEqual(self.installed().read_bytes(), b"ELF demo 2\n")
        self.assertEqual(len(self.record()), 1)

    def test_short_f_is_force(self):
        self.fake()
        self.install()
        self.fake(content=b"new")
        self.install("-f")
        self.assertEqual(self.installed().read_bytes(), b"new")

    def test_a_file_that_install_did_not_write_is_not_replaced_without_force(self):
        self.fake()
        (self.root / "bin").mkdir(parents=True)
        self.installed().write_bytes(b"from cargo")
        _, err = self.install(code=1)
        self.assertIn("was not installed by `cargo rattle`", err)
        self.assertEqual(self.installed().read_bytes(), b"from cargo")

    def test_force_may_replace_a_file_that_install_did_not_write(self):
        self.fake()
        (self.root / "bin").mkdir(parents=True)
        self.installed().write_bytes(b"from cargo")
        self.install("--force")
        self.assertEqual(self.installed().read_bytes(), b"ELF demo 1\n")

    def test_a_folder_in_the_way_is_never_replaced(self):
        self.fake()
        (self.root / "bin" / "demo").mkdir(parents=True)
        _, err = self.install("--force", code=1)
        self.assertIn("is a folder", err)
        self.assertTrue(self.installed().is_dir())

    def test_a_second_program_does_not_disturb_the_first(self):
        self.fake(listed=["//:one", "//:two"])
        self.install("--bin", "one")
        self.install("--bin", "two")
        self.assertEqual(sorted(self.record()), ["one", "two"])
        self.assertTrue(self.installed("one").is_file())


class Failures(Case):
    def test_a_failed_build_installs_nothing_and_keeps_the_old_program(self):
        self.fake()
        self.install()
        self.fake(build_status=1)
        _, err = self.install("--force", code=1)
        self.assertIn("nothing was installed", err)
        self.assertEqual(self.installed().read_bytes(), b"ELF demo 1\n")
        self.assertEqual(self.record()["demo"]["label"], "//:demo")

    def test_a_failed_build_makes_no_folder(self):
        self.fake(build_status=1)
        self.install(code=1)
        self.assertFalse(self.root.exists())

    def test_an_output_that_is_not_there_is_refused(self):
        self.fake(make=False)
        _, err = self.install(code=1)
        self.assertIn("is not where", err)
        self.assertFalse(self.root.exists())

    def test_a_failed_info_is_refused(self):
        self.fake(info_status=1)
        self.install(code=1)
        self.assertFalse(self.root.exists())

    def test_an_output_that_is_a_folder_is_refused(self):
        fake = self.fake(make=False)
        (fake.out / "demo").mkdir(parents=True)
        self.install(code=1)
        self.assertFalse(self.root.exists())

    def test_bazel_missing_is_a_refusal(self):
        cargo_rattle.run_bazel = self._run_bazel
        with mock.patch.dict(os.environ, {"BAZEL": "no-such-bazel-here"}):
            _, err = self.install(code=1)
        self.assertIn("is not installed", err)

    def test_a_broken_record_is_refused_and_left_alone(self):
        self.fake()
        self.root.mkdir()
        (self.root / ".rattle-install.json").write_text("not json")
        _, err = self.install(code=1)
        self.assertIn("cannot be used", err)
        self.assertEqual((self.root / ".rattle-install.json").read_text(), "not json")
        self.assertFalse((self.root / "bin").exists())

    def test_a_record_of_another_format_is_refused(self):
        self.fake()
        self.root.mkdir()
        (self.root / ".rattle-install.json").write_text(
            json.dumps({"format_version": 2, "installs": {}}))
        self.install(code=1)

    def test_a_record_entry_with_a_bad_name_is_refused(self):
        self.fake()
        self.root.mkdir()
        (self.root / ".rattle-install.json").write_text(json.dumps(
            {"format_version": 1, "installs": {"../x": {"path": "p", "label": "l"}}}))
        self.install(code=1)


class FromTheIndex(Case):
    def test_a_name_is_refused_with_the_reason_and_builds_nothing(self):
        fake = self.fake()
        with _cwd(self.module):
            got, out, err = run_cargo_rattle("install", "http", "--root", str(self.root))
        self.assertEqual(got, 1, out + err)
        self.assertIn("open question of the RFC", err)
        self.assertEqual(fake.calls, [])
        self.assertFalse(self.root.exists())

    def test_name_at_version_is_read_and_refused_the_same_way(self):
        fake = self.fake()
        got, _, err = run_cargo_rattle("install", "http@0.1.0")
        self.assertEqual(got, 1)
        self.assertIn("cannot install http from the index yet", err)
        self.assertEqual(fake.calls, [])

    def test_a_bad_name_or_version_is_named_as_such(self):
        for argv in (["Bad_Name"], ["http@1.0"], ["http", "--version", "x"]):
            got, _, err = run_cargo_rattle("install", *argv)
            self.assertEqual(got, 1)
            self.assertIn("not a package name", err)

    def test_a_name_and_path_together_are_refused(self):
        got, _, err = run_cargo_rattle("install", "http", "--path", str(self.module))
        self.assertEqual(got, 1)
        self.assertIn("not both", err)

    def test_version_with_path_is_refused(self):
        got, _, err = run_cargo_rattle("install", "--path", str(self.module), "--version", "1.0.0")
        self.assertEqual(got, 1)
        self.assertIn("--path takes none", err)

    def test_nothing_to_install_is_refused(self):
        got, _, err = run_cargo_rattle("install", "--root", str(self.root))
        self.assertEqual(got, 1)
        self.assertIn("nothing to install", err)


class Root(Case):
    def test_flag_beats_environment(self):
        os.environ["CARGO_INSTALL_ROOT"] = "/elsewhere"
        self.assertEqual(cargo_rattle.install_root(str(self.root)), self.root.resolve())

    def test_cargo_install_root_beats_cargo_home(self):
        env = {"CARGO_INSTALL_ROOT": str(self.root / "a"), "CARGO_HOME": str(self.root / "b")}
        self.assertEqual(cargo_rattle.install_root(None, env), (self.root / "a").resolve())

    def test_cargo_home_then_dot_cargo(self):
        self.assertEqual(cargo_rattle.install_root(None, {"CARGO_HOME": str(self.root)}),
                         self.root.resolve())
        self.assertEqual(cargo_rattle.install_root(None, {}), (Path.home() / ".cargo").resolve())

    def test_an_empty_variable_counts_as_unset(self):
        self.assertEqual(cargo_rattle.install_root(None, {"CARGO_INSTALL_ROOT": ""}),
                         (Path.home() / ".cargo").resolve())

    def test_the_variable_is_used_by_the_command(self):
        self.fake()
        os.environ["CARGO_INSTALL_ROOT"] = str(self.root)
        self.install(root=False)
        self.assertTrue(self.installed().is_file())

    def test_a_missing_path_entry_is_a_warning_not_a_failure(self):
        self.fake()
        os.environ["PATH"] = ""
        _, err = self.install()
        self.assertIn("is not in your PATH", err)

    def test_a_path_entry_that_has_bin_gives_no_warning(self):
        self.fake()
        (self.root / "bin").mkdir(parents=True)
        os.environ["PATH"] = str(self.root / "bin")
        _, err = self.install()
        self.assertNotIn("PATH", err)


class ListAndUninstall(Case):
    def test_list_of_an_empty_root_prints_nothing_and_builds_nothing(self):
        fake = self.fake()
        out, _ = self.run_cmd("install", "--list", "--root", str(self.root))
        self.assertEqual(out, "")
        self.assertEqual(fake.calls, [])

    def test_list_shows_name_version_and_source(self):
        self.fake(listed=["//:b", "//:a"])
        self.install("--bin", "b")
        self.install("--bin", "a")
        out, _ = self.run_cmd("install", "--list", "--root", str(self.root))
        self.assertEqual(out, "a v0.2.0 (%s)\nb v0.2.0 (%s)\n" % (self.module, self.module))

    def test_list_sorts_a_record_that_is_not_sorted(self):
        self.root.mkdir()
        entry = {"package": None, "version": None, "path": "/p", "label": "//:x"}
        (self.root / ".rattle-install.json").write_text(json.dumps(
            {"format_version": 1, "installs": {"zed": entry, "alpha": entry}}))
        out, _ = self.run_cmd("install", "--list", "--root", str(self.root))
        self.assertEqual(out, "alpha (/p)\nzed (/p)\n")

    def test_list_takes_nothing_else(self):
        self.run_cmd("install", "--list", "--force", "--root", str(self.root), code=1)
        self.run_cmd("install", "--list", "http", "--root", str(self.root), code=1)

    def test_uninstall_removes_the_file_and_the_record(self):
        self.fake()
        self.install()
        out, _ = self.run_cmd("uninstall", "demo", "--root", str(self.root))
        self.assertFalse(self.installed().exists())
        self.assertEqual(self.record(), {})
        self.assertIn("removed demo", out)

    def test_uninstall_leaves_other_programs(self):
        self.fake(listed=["//:one", "//:two"])
        self.install("--bin", "one")
        self.install("--bin", "two")
        self.run_cmd("uninstall", "one", "--root", str(self.root))
        self.assertTrue(self.installed("two").is_file())
        self.assertEqual(sorted(self.record()), ["two"])

    def test_uninstall_removes_a_repeated_name_once(self):
        self.fake(listed=["//:one", "//:two"])
        self.install("--bin", "one")
        self.install("--bin", "two")
        out, err = self.run_cmd("uninstall", "one", "two", "one", "--root", str(self.root))
        self.assertFalse(self.installed("one").exists())
        self.assertFalse(self.installed("two").exists())
        self.assertEqual(self.record(), {})
        self.assertEqual(out.count("removed one"), 1)
        self.assertEqual(out.count("removed two"), 1)
        self.assertNotIn("already gone", err)
        self.assertNotIn("Traceback", err)

    def test_uninstall_refuses_a_repeated_missing_name_once(self):
        self.fake()
        self.install()
        _, err = self.run_cmd("uninstall", "other", "other", "--root", str(self.root), code=1)
        self.assertEqual(err.count('"other"'), 1)
        self.assertIn("nothing was removed", err)
        self.assertTrue(self.installed().is_file())
        self.assertIn("demo", self.record())

    def test_uninstall_refuses_a_file_it_did_not_install_and_deletes_nothing(self):
        self.fake()
        self.install()
        (self.root / "bin" / "other").write_bytes(b"x")
        _, err = self.run_cmd("uninstall", "demo", "other", "--root", str(self.root), code=1)
        self.assertIn('"other"', err)
        self.assertTrue((self.root / "bin" / "other").is_file())
        self.assertTrue(self.installed().is_file())
        self.assertIn("demo", self.record())

    def test_uninstall_does_not_follow_a_path_out_of_bin(self):
        self.fake()
        self.install()
        outside = self.root / "outside"
        outside.write_bytes(b"x")
        self.run_cmd("uninstall", "../outside", "--root", str(self.root), code=1)
        self.assertTrue(outside.is_file())

    def test_uninstall_of_a_file_that_is_gone_still_clears_the_record(self):
        self.fake()
        self.install()
        self.installed().unlink()
        _, err = self.run_cmd("uninstall", "demo", "--root", str(self.root))
        self.assertIn("already gone", err)
        self.assertEqual(self.record(), {})

    def test_uninstall_never_removes_a_folder(self):
        self.fake()
        self.install()
        self.installed().unlink()
        self.installed().mkdir()
        self.run_cmd("uninstall", "demo", "--root", str(self.root), code=1)
        self.assertTrue(self.installed().is_dir())
        self.assertIn("demo", self.record())

    def test_a_program_can_be_installed_again_after_uninstall(self):
        self.fake()
        self.install()
        self.run_cmd("uninstall", "demo", "--root", str(self.root))
        self.install()
        self.assertTrue(self.installed().is_file())


if __name__ == "__main__":
    unittest.main()
