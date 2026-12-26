- Start date: 2026-12-19
- RFC PR: #157
- Status: accepted on 23 December 2026, with the three answers under [Decided questions](#decided-questions)
- Tracking issue: #69

# Summary

**`cargo rattle`** is a package manager for Rattle: a way to use other people's crates in a program. A package is an archive of source files with a manifest, `Rattle.json`. It brings no build file, and nothing in it runs when it is fetched. Our own Bazel extension reads the manifest, checks the archive's SHA-256, writes the build file itself, and proves the crates like your own. There is no registry at first, and no step needs a server of ours.

# Motivation

Rattle has no package manager ([the guide](../rattle/docs/GUIDE.md) says so, and the README names it as missing). A backend (#69) needs an HTTP parser, JSON and a router, and they shouldn't all have to live in this repository.

Two ways exist today, and neither is good enough:

| Today | What goes wrong |
|---|---|
| Depend on a Bazel module with Rattle crates, as [`tests/outside`](../rattle/tests/outside) depends on us | [The threat model](../rattle/docs/THREAT_MODEL_DETAILS.md#the-adversary) warns against it: "Any module that you depend on can run code that changes our rules or the checked results, even if you use none of its targets. So it can make any claim pass." |
| Copy the files, and write a build file for them | That is what the threat model advises. But nobody sees which version it was, what changed in the next one, or that two libraries need different ones |

So this RFC makes the safe way the easy one: it copies the files and writes the build file, with versions.

# Guide-level explanation

A program that wants the crate `http` lists it in `Rattle.json`, beside its `MODULE.bazel`:

```json
{
  "requires": {"http": "0.1.0"},
  "packages": {
    "http": {
      "version": "0.1.0",
      "url": "https://github.com/someone/http/releases/download/v0.1.0/http-0.1.0.zip",
      "sha256": "9f2c…"
    }
  }
}
```

`MODULE.bazel` names that file once, and each package that the build files use:

```python
crates = use_extension("@rattle//bazel:crates.bzl", "crates")
crates.from_file(file = "//:Rattle.json")
use_repo(crates, "http")
```

Then it is a crate like any other:

```python
rattle_binary(
    name = "server",
    deps = ["@rattle//library/std", "@http//http"],
)
```

Building `server` proves `http` too, from its source. Nobody has to believe the author that it was proved.

While you work on both at once, give a folder in place of the URL: `"http": {"version": "0.1.0", "path": "../http"}`.

**To publish a package**, make a `.zip` archive with one folder, `NAME-VERSION` (like `http-0.1.0`), and put a `Rattle.json` at the root of that folder:

```json
{
  "name": "http",
  "version": "0.1.0",
  "rattle": "07649c6b7bb76336333f2376bc4f053b8fa17aec",
  "requires": {"ascii": "0.2.0"},
  "crates": {
    "http": {"path": "http", "deps": ["std", "ascii"]},
    "http_testing": {"path": "testing", "deps": ["std", "http"]}
  }
}
```

Each crate's folder has the usual `src/`, `specs/`, `lemmas/` and `proofs/`. `rattle` is the commit that the author proved it with. It is a hint for when a proof no longer checks, and decides nothing.

**What to read before you use one.** The same as for any crate: its contracts and `specs/`, and not `proofs/`. For a package, `bazel run @http//:review` prints that part alone: the contracts, the `specs/`, the axioms, and the modules that its theorem leaves out. Given an older version too, it prints what changed in them. Other package managers can show you only all of the code that changed. Here an update can change 2,000 lines of code and proofs, and if no contract changed, and nothing that the contracts cite, it still promises what it promised before.

## The name

We follow Rust. Cargo runs any program named `cargo-NAME` on `PATH` as `cargo NAME`, so our command is the program `cargo-rattle`, run as `cargo rattle`, beside Rust's own `cargo`, which AnTT still uses. A package's code is crates, the index lives at `crates.openrattle.org`, and the Bazel extension is `crates.bzl`. The manifest is `Rattle.json`, after `Cargo.toml`, but in JSON: Bazel's Starlark reads JSON and has no TOML reader, and the lowercase `rattle.toml` already names a repository's settings, which a case-blind disk would confuse with `Rattle.toml`. The draft's name, Buzztail (a nickname of a small rattlesnake), was dropped on 2026-12-21 for a plain name a newcomer reads at once.

# Reference-level explanation

## What a package may have

The extension takes an allow-list, so that a package is data:

| Part | Rule |
|---|---|
| Files | Below each crate's `src/`, `specs/`, `lemmas/` and `proofs/`, only `.rt`, `.rs` and `.antt` files become visible to the build. A build file, a `.bzl` file or a symbolic link in one of those folders is an error. Whatever lies elsewhere in the archive is ignored |
| Archive | A `.zip` with the folder `NAME-VERSION`, at most 32 MiB, from an `https://` URL (or `file:///`) whose `sha256` matches. In Bazel 9.3.1, the tar reader links to files outside of the archive, and both readers write outside of it for an entry named `../x`, unless entries outside of one folder are skipped |
| `path` | Relative, with no `..` |
| A crate's settings | `deps`, `test_deps`, `axioms`, `const_eval`, `sliced`, `unproved`, `unproved_tests` and the limits on memory and threads. Any other key is an error |
| Foreign code | No `cc_deps` or `rust_deps`, and no `proved = False`. This can be its own RFC |

From this the extension writes one `BUILD.bazel` for each crate, with one `rattle_library` call. Strings from the manifest are quoted by the extension, and names have to be identifiers, so a manifest can't add a line to that file.

## Versions

- A version has three numbers. `requires` gives the least version that will do. One with the same first number is taken to be compatible, or with the same first two if the first is 0.
- A program has one version of each package.
- **The build doesn't choose versions, and only checks them.** The program's `packages` has to list every package that is needed, also indirectly. If one is missing or too old, the build stops and prints the line to add. `packages` in any manifest but the program's own is ignored.

So `Rattle.json` is the lock file as well. A new release by someone else can't change a build.

The least set of versions that meets every `requires` is unique, as in Go's [minimal version selection](https://go.dev/ref/mod#minimal-version-selection). So the later command can fill in `packages` without a solver.

## Names

A crate is known by its name alone, so two crates in one program can't share one ([`rules.bzl`](../rattle/bazel/rules.bzl) has a TODO on it). With packages this would hurt soon. Until crates have ids, a package's name has no underscore, and its crates are named after it: `http`, or `http_` and more. So the part before the first underscore says whose crate it is, and two packages with different names don't clash. A package can't take the name of a crate in our `library/`. A clash with a crate of your own program is an error, as it is today.

## Finding packages

At first you find the URL yourself. Later an index can be a Git repository with one JSON file for each package: its versions, URLs and hashes. A new version is a pull request there, and CI checks that the archive has that hash and that its name is the author's to use. A copy of it works as well as the original.

## Steps

Each is one PR, or a few:

1. `bazel/crates.bzl` with `path` alone: the allow-list, the written build file, and the rule on names. Tests for each refusal, and a program that uses a package, next to `tests/outside`. `bazel build --nobuild` is enough for most of them.
2. `url` and `sha256`.
3. The check of `requires`.
4. `review`. A build already writes each crate's contracts to a file for the crates above it, but for the compiler to read. This needs a form for people.
5. The index, and the command `cargo rattle`: `cargo rattle add http` fills in `packages`, `cargo rattle update` takes newer versions, and `cargo rattle review` is step 4 under a shorter name.

# Soundness and the trusted base

**What becomes trusted.** `crates.bzl`, which is part of our build rules, and so in a place that is trusted already. Bazel's JSON decoder, and its check of SHA-256. The threat model trusts Bazel and SHA-256 today.

**What stops being trusted.** The build files and Bazel code of whoever wrote a library, for anyone who would have used it as a Bazel module.

**Why no false proof passes.** A package's crate goes through `rattle_library` like one in this repository, with its own source, so AnTT checks it in your build. The extension never takes a checked proof from a package. What a verified build guarantees is about every run of the whole program, so it rests on each crate below, wherever its files came from.

**What it doesn't solve.** The author of a package can still mislead a reader, as the threat model says of any dependency: with a weak `ensures`, with a macro that declares items in your crate, or with text that looks unlike how it parses. `review` shows what to read, but someone has to read it. And SHA-256 says that the archive is the one you chose, and not that its author is honest.

A package with axioms can't hide them: our rules already ask that a crate lists all those of its dependencies, and the verdict prints them.

# Drawbacks

- **Each program proves its dependencies again.** That costs time, and for a large library a lot. Sharing checked proofs would mean trusting whoever made them.
- **You write `packages` by hand until step 5.** The errors say what to write, but it is still copying.
- **One version of each package in a program.** A large program can get stuck between two libraries that need incompatible versions of a third.
- It ties packages to Bazel, as everything that is proved is today. The manifest is plain JSON, so another tool could read it.

# Alternatives

- **Bazel modules, with a registry of our own.** This is the least work, since a [Bazel registry](https://bazel.build/external/registry) can be a folder of files, with versions and hashes. But each package would then bring Bazel code that runs in your build, and could make any claim pass. For a language whose point is the proof, that is the wrong default.
- **Cargo and crates.io.** Cargo knows nothing of contracts and proofs, and its packages may have build scripts and procedural macros that run on your machine. Rattle has neither.
- **TOML for the manifest.** It is nicer to write by hand and allows comments. But Bazel's language decodes JSON and not TOML, so it would need a parser that we'd have to trust. `antt-project.json` is JSON as well.
- **Do nothing.** People will use Bazel modules, because they work, and the warning is one paragraph in a long page.

# Prior art

| System | What we take | What we don't |
|---|---|---|
| [Go](https://go.dev/blog/supply-chain) | The least versions, one file that fixes the build, and no change without an edit | The checksum database. It tells everyone if a version's contents ever change. An index in Git does part of that |
| [Zig](https://nesbitt.io/2026/07/09/unboxed-zig.html) | URLs with hashes, no registry, and a manifest that is data | `build.zig`, a program of each dependency that runs in your build |
| [Lean's Lake and Reservoir](https://chains.proj.kth.se/lean-reservoir.html) | An index that only points at sources | Manifests in Lean, which can run any code, and a lock file that pins commits with no hash of the files |
| Cargo | `requires` with compatible versions | Build scripts, and a solver |
| [Bazel's registry](https://github.com/bazelbuild/bazel-central-registry) | An index that takes new versions as pull requests | See the alternatives |

One lesson from GitHub: the archives that it makes for a tag have no promise of stable bytes, and in January 2023 their [checksums changed](https://github.blog/changelog/2023-01-30-git-archive-checksums-may-change) for a while. A package's archive should be a file that its author uploads to a release. The docs have to say this, and the index can require it.

# Decided questions

Decided on 23 December 2026:

- **A package can't bring foreign code at first.** Its own RFC can add that. Until then code that calls the kernel, such as the sockets of #69's stage B1, stays in this repository.
- **The rule on names holds until crates have ids.** The index refuses more than this rule asks: a package's name there is lower-case letters and digits, so neither `_` nor `-` can make two names look alike.
- **Libraries of AnTT alone come in the second version.** They need an `antt_library` and a `rattle_logic` in place of a `rattle_library`; the HTTP grammar of #155 is one.

# Unresolved questions

These can wait:

- Files that aren't code, such as test data.
- Signatures, and who may publish under a name.
- Sharing checked proofs, and whom to trust for them.

# Revisions

- 2026-12-19: first draft.
- 2026-12-19: the name Buzztail.
- 2026-12-21: names that follow Rust: `cargo rattle` (the program `cargo-rattle`), `Rattle.json`, `crates.bzl`, `crates.openrattle.org`.
- 2026-12-19: step 2 takes a `.zip` with one folder, as above.
- 2026-12-23: accepted, with the three questions decided.
