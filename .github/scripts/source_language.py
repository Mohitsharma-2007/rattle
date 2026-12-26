#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Every source file is in the language its folder is written in.

Open Rattle is written in Rattle. A `.rs` file is Rattle too, in its Rust dialect
(rattle/tests/dialect/README.md), but only where the Rattle compiler builds it. Until
24 Dec 2026 only rustc built stack/ in CI, so it was Rattle by name alone (MISTAKES.yaml
stack-was-rattle-in-name-only). This reads names and a few lines, builds nothing, and refuses:

- rust-outside: a `.rs` file outside antt/, rattle/ and stack/;
- cargo: a Cargo.toml, Cargo.lock or build.rs in stack/, or a Cargo.toml outside CARGO;
- crate-not-built: a crate of stack/ that CRATES of stack/test.sh does not name, so that
  stack/rattle.sh, which reads that list, would never build it with Rattle;
- rustc-only: a `.rs` file of stack/ outside a crate's src/ and outside RUSTC_ONLY;
- two-files: NAME.rt beside NAME.rs or NAME/mod.rs in stack/, which Rattle refuses;
and with --base REF, against that commit:
- hidden-from-rattle: more `#[cfg(panic = "unwind")]` lines in a crate than before
  (what it marks is in rustc's build and not in Rattle's);
- contracts-lost: NAME.rt gone and NAME.rs there in its place.

    python3 -B .github/scripts/source_language.py [--base REF]
"""
import re
import subprocess
import sys

RUST_ROOTS = ("antt/", "rattle/", "stack/")
# Upstream's Rust, built with Cargo, and the hosts that have to be Rust.
CARGO = ("antt/", "rattle/bootstrap/image/", "rattle/examples/hello-world-timing/rust/",
         "rattle/examples/ptx-host/")
# Rattle has no target for a browser or for macOS, so rustc alone builds these.
RUSTC_ONLY = ("stack/ui-web/examples/", "stack/ui-web/tests/", "stack/ui-desktop/examples/",
              "stack/ui-live/examples/", "stack/ui-primitives/examples/", "stack/ui-state/browser/",
              "stack/cargo-rattle/windows/")
HIDDEN = '#[cfg(panic = "unwind")]'
ROOTS = ("src/lib.rs", "src/main.rs")


def crates(test_sh):
    """The folders that CRATES of stack/test.sh names."""
    block = re.search(r"^CRATES=\(\n(.*?)^\)", test_sh, re.S | re.M)
    return set(re.findall(r'^\s*"([^:"]+):', block.group(1), re.M)) if block else set()


def crate_of(path):
    parts = path.split("/")
    return parts[1] if len(parts) > 2 and parts[0] == "stack" else None


def state_problems(files, built):
    """What is wrong in a tree: `files` are its tracked paths, `built` the crates of test.sh."""
    out, have = [], set(files)
    for f in sorted(files):
        name = f.rsplit("/", 1)[-1]
        if f.endswith(".rs") and not f.startswith(RUST_ROOTS):
            out.append(f"rust-outside: {f}: Rust source belongs to antt/ (the proof checker), and Rattle's "
                       "Rust dialect to rattle/ and stack/. Write this in Rattle (.rt), or in Python if it is a tool")
        if f.startswith("stack/") and name in ("Cargo.toml", "Cargo.lock", "build.rs"):
            out.append(f"cargo: {f}: a crate of stack/ uses the standard library only and Cargo never builds it; "
                       "name it in CRATES of stack/test.sh instead")
        elif name == "Cargo.toml" and not f.startswith(CARGO):
            out.append(f"cargo: {f}: a new Cargo crate is a new program in Rust. Rattle code needs no Cargo.toml; "
                       "if this must be Rust, add its folder to CARGO in this script and say why in the pull request")
        crate = crate_of(f)
        if crate is None:
            continue
        rest = f.split("/", 2)[2]
        if rest in ROOTS and crate not in built:
            out.append(f"crate-not-built: {f}: stack/{crate} is not in CRATES of stack/test.sh, so neither rustc nor "
                       "the Rattle compiler (stack/rattle.sh) would build it. Add its line there")
        if f.endswith(".rs") and name != "build.rs" and not rest.startswith("src/") and not f.startswith(RUSTC_ONLY):
            out.append(f"rustc-only: {f}: a .rs file outside its crate's src/ is built by rustc alone, never by Rattle. "
                       f"Move it under stack/{crate}/src/ so that stack/rattle.sh builds it")
        if f.endswith(".rt") and (f[:-3] + ".rs" in have or f[:-3] + "/mod.rs" in have):
            out.append(f"two-files: {f}: the same module also has a .rs file. Rattle refuses a module with two files, "
                       "so the crate builds with rustc only. Give the .rs copy another name")
    return out


def hidden(texts):
    """crate -> how many lines hide a test or a module from the Rattle build."""
    count = {}
    for path, text in texts.items():
        if path.endswith(".rs") and crate_of(path):
            count[crate_of(path)] = count.get(crate_of(path), 0) + text.count(HIDDEN)
    return count


def delta_problems(old_files, new_files, old_hidden, new_hidden):
    """What a change makes worse."""
    out, new = [], set(new_files)
    for crate in sorted(new_hidden):
        was, now = old_hidden.get(crate, 0), new_hidden[crate]
        if now > was:
            out.append(f"hidden-from-rattle: stack/{crate}: {now} lines say {HIDDEN}, and {was} before. What it marks "
                       "is tested by rustc and left out of the Rattle build. Write the test so that Rattle runs it too")
    for f in sorted(set(old_files) - new):
        if f.endswith(".rt") and f.startswith(("stack/", "rattle/")) and f[:-3] + ".rs" in new:
            out.append(f"contracts-lost: {f} became {f[:-3]}.rs: a .rs file can hold no contract. Keep the .rt file")
    return out


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def tree(ref):
    """The paths of a commit, and the text of each stack/ file that has the mark."""
    files = [f for f in git("ls-tree", "-rz", "--name-only", ref).split("\0") if f]
    marked = git("grep", "-lF", HIDDEN, ref, "--", "stack/").splitlines() if any(
        f.startswith("stack/") for f in files) else []
    texts = {m.split(":", 1)[1]: git("show", m) for m in marked}
    return files, texts


def main(argv):
    base = argv[argv.index("--base") + 1] if "--base" in argv else None
    files, texts = tree("HEAD")
    problems = state_problems(files, crates(git("show", "HEAD:stack/test.sh")))
    if base:
        old_files, old_texts = tree(base)
        problems += delta_problems(old_files, files, hidden(old_texts), hidden(texts))
    for line in problems:
        print(f"source_language: {line}", file=sys.stderr)
    if problems:
        print(f"source_language: {len(problems)} problem(s). We write Rattle: see the rule "
              "\"We write Rattle\" in CONTRIBUTING.yaml", file=sys.stderr)
        return 1
    print(f"source_language: ok ({sum(f.endswith('.rs') for f in files)} .rs and "
          f"{sum(f.endswith('.rt') for f in files)} .rt files)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
