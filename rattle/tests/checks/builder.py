# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""Builds crates and programs with a `rattle` and no Bazel, and with no proofs. What is built is kept under its sources' hash."""
from dataclasses import dataclass
from pathlib import Path
import hashlib
import subprocess
import sys
import threading
import time

from graph import Crate, Graph, Unsupported, absolute, crate_words, is_library

BUILD_SECONDS = 600
# One step may not take more than this, since nothing else here limits it.
MEGABYTES = 12000
# A compiler builds for x86-64 Linux if it isn't told otherwise.
TARGET = ["--target", "arm64-macos"] if sys.platform == "darwin" else []


class Failure(Exception):
    """What went wrong in a test, or in the building of one."""


@dataclass
class Built:
    """A crate with its files, and every crate below it, with dependencies first."""
    crate: Crate
    stem: Path
    key: str
    direct: list
    below: list
    is_tested: bool = False
    lists_tests: bool = False

    @property
    def all(self):
        return self.below + [self]


class Builder:
    def __init__(self, rattle, compiler, cache, threads=1, seconds=BUILD_SECONDS):
        self.compiler, self.cache, self.threads, self.seconds = compiler, cache, threads, seconds
        self.graph = Graph(rattle)
        self.identity = hashlib.sha256(compiler.read_bytes()).hexdigest()
        self.lock, self.done = threading.Lock(), {}

    def once(self, key, make):
        """What make() returns or raises, from the first of the threads that ask."""
        with self.lock:
            event = self.done.get(key)
            is_first = event is None
            if is_first:
                event = self.done[key] = [threading.Event(), None, None]
        if is_first:
            try:
                event[1] = make()
            except Exception as error:
                event[2] = error
            event[0].set()
        event[0].wait()
        if event[2]:
            raise event[2]
        return event[1]

    def step(self, words, output):
        """Runs the compiler. Its output appears whole or not at all."""
        partial, seconds = output.with_name(output.name + ".partial"), self.seconds
        run = subprocess.Popen([str(self.compiler), *map(str, words), "--output", str(partial)], cwd=self.graph.rattle,
                               stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        start = time.monotonic()
        while True:
            try:
                said, _ = run.communicate(timeout=2)
                break
            except subprocess.TimeoutExpired:
                used = subprocess.run(["ps", "-o", "rss=", "-p", str(run.pid)], capture_output=True, text=True).stdout.strip()
                too_much = f"for {seconds} seconds" if time.monotonic() - start > seconds else f"out of its {MEGABYTES} MB" if int(used or 0) > MEGABYTES << 10 else ""
                if too_much:
                    run.kill()
                    run.communicate()
                    raise Failure(f"the {words[0]} step ran {too_much}")
        if run.returncode:
            raise Failure(f"the {words[0]} step ended with {run.returncode}: {shown(said)}")
        partial.rename(output)

    def files(self, crate, is_tested, deps):
        root = self.graph.path(crate.root)
        if not root.exists():
            generated = self.graph.rattle / "build" / crate.package / "src/lib.rt"
            if not generated.exists():
                raise Failure(f"its source {crate.root} is not there: `generate_sources` of bootstrap/steps.sh writes it")
            root = generated
        digest = hashlib.sha256(f"{self.identity} {crate.label} {is_tested} {sorted(crate.attributes.items(), key=str)} {crate_words(crate, [])}".encode())
        for dep in deps:
            digest.update(dep.key.encode())
        folder = root.parent
        for file in sorted(it for it in folder.rglob("*") if it.is_file()):
            digest.update(str(file.relative_to(folder)).encode() + b"\0" + hashlib.sha256(file.read_bytes()).digest())
        return root, digest.hexdigest()

    def crate(self, label, is_tested=False):
        return self.once(("crate", label, is_tested), lambda: self._crate(label, is_tested))

    def _crate(self, label, is_tested):
        crate = self.graph.crate(label)
        given = crate.attributes
        if given.get("cc_deps") is not None or given.get("rust_deps") is not None:
            raise Unsupported(f"{crate.name} calls foreign code, which Bazel links")
        labels = [absolute(it, crate.package) for it in list(given.get("deps", [])) + (given.get("test_deps", []) if is_tested else [])]
        if given.get("uses_core", True):
            labels.insert(0, "//library/core:core")
        return self.make(crate, [self.crate(it) for it in dict.fromkeys(labels)], is_tested)

    def make(self, crate, direct, is_tested=False, lists_tests=False):
        below = list({id(it): it for dep in direct for it in dep.all}.values())
        names = {}
        for it in below:
            if names.setdefault(it.crate.name, it) is not it:
                raise Failure(f"two crates are named {it.crate.name}")
        root, key = self.files(crate, is_tested, direct)
        built = Built(crate, self.cache / f"{crate.name}-{key[:24]}" / crate.name, key, direct, below, is_tested, lists_tests)
        built.root = root
        built.stem.parent.mkdir(parents=True, exist_ok=True)
        self.source_step(built, "interface", ".rti")
        # `build` can't list the tests of a crate's dependencies, so it is given the harness as these steps leave it.
        if not crate.is_binary or is_tested or lists_tests:
            self.source_step(built, "bodies", ".rtb")
        return built

    def source_step(self, built, step, extension, options=()):
        output = Path(f"{built.stem}{extension}")

        def make():
            if output.exists():
                return
            library = [built.crate.name] if is_library(built.crate) else []
            words = [step, "--crate-name", built.crate.name, "--threads", self.threads, *crate_words(built.crate, library, built.is_tested), *options]
            for dep in built.direct:
                words += ["--interface", f"{dep.stem}.rti"]
                if step in ("interface", "bodies", "object", "test-list") or built.crate.attributes.get("const_eval"):
                    words += ["--codegen-interface", f"{dep.stem}.rtc"]
            if step == "interface":
                words += ["--codegen-output", f"{built.stem}.rtc"]
            if step == "bodies":
                words += ["--export-output", f"{built.stem}.rtg"]
            self.step([*words, built.root], output)

        self.once((str(built.stem), step), make)
        return output

    def object_step(self, built, level):
        """Writes the code of a crate that `build` links for x86-64, and looks for beside the .rti, as in bazel/rules.bzl."""
        if "--baseline" in level:
            self.source_step(built, "object", ".rto", ["--baseline"])
            return
        output = Path(f"{built.stem}.rts")

        def make():
            if output.exists():
                return
            library = [built.crate.name] if is_library(built.crate) else []
            words = ["object", "--crate-name", built.crate.name, "--threads", self.threads, *crate_words(built.crate, library, built.is_tested)]
            self.step([*words, *fuel_words(built.crate.attributes), f"{built.stem}.rtb", *(f"{it.stem}.rtg" for it in built.below)], output)

        self.once((str(built.stem), "dev object"), make)

    def program(self, built, level):
        """An executable for this system. The crates below are already built, and each has its files beside its .rti."""
        # A harness is named by its .rti too. For ARM64, and at O3, `build` makes the code of every crate from the .rtb.
        if not TARGET and "-O3" not in level:
            for it in built.all if built.lists_tests else built.below:
                self.object_step(it, level)
        name = "-".join(it.strip("-") for it in level) or "dev"
        output = Path(f"{built.stem}.{name}")

        def make():
            if output.exists():
                return
            given = built.crate.attributes
            library = [it.crate.name for it in built.all if is_library(it.crate)]
            words = ["build", "--unproved", *TARGET, *level, "--crate-name", built.crate.name,
                     "--threads", self.threads, *crate_words(built.crate, library, built.is_tested)]
            for option in ("foreign_stack", "stack_size", "table_space"):
                if given.get(option):
                    words += ["--" + option.replace("_", "-"), given[option]]
            for it in built.all:
                root = built.root if it is built and not built.lists_tests else f"{it.stem}.rti"
                words.append(",".join([f"{it.crate.name}={root}", *(dep.crate.name for dep in it.direct)]))
            self.step(words, output)

        self.once((str(built.stem), name), make)
        return output


def shown(data, most=1500):
    text = data.decode(errors="replace").strip()
    return text if len(text) <= most else text[:most // 2] + "\n...\n" + text[-most // 2:]


def level_words(given):
    if given.get("baseline"):
        return ["--baseline"]
    if given.get("o3"):
        return ["-O3", *(["--whole-program"] if given.get("whole_program") else []),
                *([] if given.get("fallback", False) else ["--no-fallback"])]
    return fuel_words(given)


def fuel_words(given):
    return ["--fuel", str(given["fuel"])] if given.get("fuel", -1) != -1 else []
