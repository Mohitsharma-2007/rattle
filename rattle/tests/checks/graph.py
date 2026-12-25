# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""The crates and the tests that the BUILD.bazel files below rattle/ name, for whoever runs them without Bazel.

A file is run as Python, which has Starlark's syntax, with rules that only write down what they are given. So a loop, a
constant or a list comprehension there needs nothing here, and neither does a new test.
"""
from dataclasses import dataclass
import ast
import re


@dataclass
class Crate:
    label: str
    root: str
    is_binary: bool
    attributes: dict

    @property
    def name(self):
        return self.label.rpartition(":")[2].partition(".")[0]

    @property
    def package(self):
        return self.label[2:].partition(":")[0]


@dataclass
class Test:
    label: str
    kind: str
    attributes: dict

    @property
    def package(self):
        return self.label[2:].partition(":")[0]


class Unsupported(Exception):
    """Why a test has no meaning on this system, or needs a tool that only Bazel gives."""


def absolute(label, package):
    """A label with its package and its name, like //library/std:std."""
    label = str(label)
    if label.startswith("@"):
        raise Unsupported(f"needs {label}, which Bazel fetches")
    if label.startswith(":"):
        return f"//{package}{label}"
    if not label.startswith("//"):
        return f"//{package}:{label}"
    return label if ":" in label else f"{label}:{label.rpartition('/')[2]}"


class Graph:
    """The targets of the BUILD.bazel files below the folder `rattle`, read as they are named."""

    def __init__(self, rattle):
        self.rattle = rattle
        self.crates, self.tests, self.packages = {}, {}, {}

    def path(self, label):
        package, _, name = label[2:].partition(":")
        return self.rattle / package / name

    def packages_of(self, pattern):
        """The packages that a pattern names, like library/std or tests/..."""
        folder = pattern.removesuffix("...").strip("/")
        if not pattern.endswith("..."):
            return [folder]
        return sorted(it.parent.relative_to(self.rattle).as_posix() for it in (self.rattle / folder).rglob("BUILD.bazel"))

    def crate(self, label):
        self.read(label[2:].partition(":")[0])
        if label not in self.crates:
            raise Unsupported(f"needs {label}, which is no rattle crate")
        return self.crates[label]

    def read(self, package):
        if package in self.packages:
            return
        self.packages[package] = []
        folder = self.rattle / package
        scope = _Scope(self, package, folder)
        file = folder / "BUILD.bazel"
        if file.exists():
            # Starlark's syntax is a part of Python's.
            exec(compile(file.read_text(), str(file), "exec"), scope)


class _Scope(dict):
    """The names that a BUILD.bazel file can use. A rule that this script doesn't know is a test that it can't run."""

    def __init__(self, graph, package, folder):
        super().__init__()
        self.graph, self.package, self.folder = graph, package, folder
        self["__builtins__"] = {name: getattr(__import__("builtins"), name) for name in (
            "True", "False", "None", "dict", "enumerate", "len", "list", "max", "min", "range", "repr", "sorted", "str",
            "tuple", "zip")}
        self["load"] = self.load
        self["glob"] = self.glob
        self["package"] = self["exports_files"] = lambda *_, **__: None
        self["package_name"] = lambda: package
        self["select"] = _usual
        for name in ("rattle_library", "rattle_binary", "printed_crate", "program_test", "errors_test", "rattle_test"):
            self[name] = getattr(self, name)

    def __missing__(self, name):
        if name.startswith("__") or name in self["__builtins__"]:
            raise KeyError(name)
        return lambda *_, **attributes: self.test(name, attributes) or ""

    def load(self, file, *names, **renamed):
        """Binds the constants that a .bzl file gives. Its functions are the rules below, or none that this script has."""
        for name, original in {**{it: it for it in names}, **renamed}.items():
            if original.isupper():
                self[name] = _constant(self.graph.path(absolute(file, self.package)), original)

    def glob(self, include, exclude=(), **_):
        found = []
        for file in sorted(self.folder.rglob("*")):
            path = file.relative_to(self.folder).as_posix()
            if file.is_file() and any(_matches(path, it) for it in include) and not any(_matches(path, it) for it in exclude):
                found.append(path)
        return found

    def label(self, name):
        return f"//{self.package}:{name}"

    def test(self, kind, attributes):
        name = attributes.get("name")
        if name and kind.endswith("_test"):
            self.graph.tests[self.label(name)] = Test(self.label(name), kind, attributes)
            self.graph.packages[self.package].append(self.label(name))

    def crate(self, stem, attributes):
        name = attributes["name"]
        root = attributes.get("root")
        if not root:
            root = next((stem + end for end in (".rs", ".rt") if (self.folder / (stem + end)).exists()), stem + ".rt")
        crate = Crate(self.label(name), absolute(root, self.package) if not str(root).startswith("@") else root,
                      stem == "src/main", attributes)
        self.graph.crates[crate.label] = crate

    def rattle_library(self, **attributes):
        self.crate("src/lib", attributes)

    def printed_crate(self, **attributes):
        """Its source is one that `generate_sources` of bootstrap/steps.sh writes."""
        self.crate("src/lib", attributes | {"const_eval": True})

    def rattle_binary(self, **attributes):
        self.crate("src/main", attributes)

    def program_test(self, **attributes):
        self.crate("src/main", attributes)
        self.test("program_test", attributes)

    def errors_test(self, **attributes):
        self.test("errors_test", attributes)

    def rattle_test(self, **attributes):
        self.test("rattle_test", attributes)


def _constant(file, name):
    for statement in ast.parse(file.read_text()).body:
        if isinstance(statement, ast.Assign) and statement.targets[0].id == name:
            return eval(ast.unparse(statement.value), {"__builtins__": {}, "select": _usual})
    raise KeyError(f"{file} has no constant {name}")


def _usual(choices):
    return choices["//conditions:default"]


def _matches(path, pattern):
    """Whether a glob has the path. ** is any number of folders, and * is a part of one name."""
    parts = re.split(r"(\*\*/|\*\*|\*)", pattern)
    regex = "".join({"**/": "(?:.*/)?", "**": ".*", "*": "[^/]*"}.get(it, re.escape(it)) for it in parts)
    return re.fullmatch(regex, path) is not None


def crate_words(crate, library, is_tested=False):
    given, name = crate.attributes, crate.name
    words = ["--library-crates", ",".join(library)] if library else []
    for feature in given.get("crate_features", []):
        words += ["--feature", f"{name}/{feature}"]
    if not given.get("debug_assertions", True):
        words += ["--no-debug-assertions", name]
    # As in bazel/proofs.bzl: with no proof that the number of an `as` fits, it keeps the low bits.
    if not given.get("proved", True):
        words += ["--lossy-casts", name]
    if given.get("crate_edition"):
        words += ["--edition", f"{name}/{given['crate_edition']}"]
    for variable, value in given.get("crate_env", {}).items():
        words += ["--env", f"{name}/{variable}={value}"]
    return words + (["--tests"] if is_tested else [])


def is_library(crate):
    return crate.package == f"library/{crate.name}"

