# Packages: a guide

This guide takes you from an empty folder to a Rattle package that you can pack, use in a program and publish. It uses only commands that `cargo rattle` has on `main`, and it says where each one stops. [The README](README.md) is the reference for every option; this page is the order to read in.

The outputs below are real, with long paths and hashes shortened. They come from running `cargo-rattle` (v0.1.0) on 21 December 2026 with Python 3.14 on Windows, in a scratch folder. Commands that need Bazel or a compiler were not run to the end here; each says so.

## What exists today

| You want to | Command | Needs |
|---|---|---|
| Start a package, build it, run it | `new`, `init`, `build`, `run`, `check`, `clean` | Python, and a [compiler package](README.md#start-a-program) |
| Make an archive of a package | `pack` | Python |
| Use a package in a program | `add URL`, `add NAME` | Python, the network for an `https://` URL, and the index for a `NAME` |
| Use a folder in place of a package | `add --path DIR` | Python |
| See the dependencies | `metadata`, `tree` | Python |
| Pin and copy them | `lock`, `vendor` | Python |
| Check a package against the index's rules | `publish`, `yank`, `unyank` | Python; `gh` only for `--submit` |
| Find and update packages | `search`, `update` | Python and a [filled index](#what-is-not-there-yet) |
| Use your own index, or short names for commands | [`.rattle/config.toml`](README.md#settings) | Python |
| Run tests | `test` | Bazel (`--doc`: a compiler) |
| Time programs | `bench` | A compiler |
| Install a program | `install --path DIR`, `uninstall` | Bazel |
| Keep and choose compilers | `toolchain` | Python; a compiler that you built or were given |
| Show a `proved` mark | `proof-status` | A `rattle.toml` |

`new` starts a package and `run` builds it with a downloaded compiler and runs it, with no proofs ([Start a program](README.md#start-a-program) says how; it never starts a compiler that lies in the current folder or above it, only one that you name or that is on `PATH`, beside the script or in `~/.rattle`, `~/Downloads` or `~`). The sections below write a package by hand, which is what `new` does for you, and publish it. Bazel builds and proves it ([Use a package](#use-a-package)).

## Install

`cargo rattle` is the Python script [`cargo-rattle`](cargo-rattle) in this folder. It needs Python 3.11 or later and nothing else. Put it on `PATH` as `cargo-rattle`, and Cargo runs it as `cargo rattle`.

On Windows, Cargo only finds `cargo-rattle.exe`: [the README](README.md#install) says how to make one, or run the script with Python instead. The first argument `rattle` that Cargo adds is optional:

```console
> python path\to\cargo-rattle pack
```

Check that it runs:

```console
$ cargo rattle --version
$ cargo rattle --help
```

## Make a package

A package is a `.zip` of source files with a manifest, `Rattle.json`. Nothing in it runs when it is fetched. Make a folder `tiny`:

```text
tiny/
  Rattle.json
  rattle.toml
  src/lib.rt
```

`Rattle.json` names the package and its crates. `path` is the crate's folder, and `deps` lists the crates it uses, and `std` is the standard library:

```json
{
  "name": "tiny",
  "version": "0.1.0",
  "crates": {
    "tiny": {"path": ".", "deps": ["std"]}
  }
}
```

`rattle.toml` holds what the index records and the manifest does not. Only `cargo rattle` reads it:

```toml
[package]
license = "Apache-2.0"
description = "Adds two numbers"
repository = "https://github.com/you/tiny"
```

`src/lib.rt`:

```rust
#![dialect(Rust)]

/// ```
/// assert_eq!(tiny::add(2, 3), 5);
/// ```
pub fn add(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}
```

The rules that `pack` and the index apply, so that you meet them here and not later:

- **A name** is lowercase letters and digits, and starts with a letter: `tiny`, not `tiny-text` or `Tiny`. The index wants 3 to 32 characters and refuses a few reserved names. A name cannot be the name of a crate in Rattle's own library.
- **A version** is three numbers, like `0.1.0`.
- **Crates are named after the package**: `tiny`, or `tiny_` and more. A crate is known by its name alone, so two packages cannot share one.
- **Only some files are seen.** Below each crate's `src/`, `specs/`, `lemmas/` and `proofs/`, the build sees `.rt`, `.rs` and `.antt` files. A build file (`BUILD.bazel`, a `.bzl` file) or a symbolic link there is an error, and `pack` leaves build files out. The build writes its own.
- **The other keys of a crate** are `deps`, `test_deps`, `axioms`, `const_eval`, `sliced`, `unproved`, `unproved_tests` and the limits on memory and threads. Any other key is an error. A package cannot have foreign code (`cc_deps`, `rust_deps`).
- **At most 32 MiB** as an archive.
- **No other package yet**: see [below](#what-is-not-there-yet).

Pack it, from inside the folder:

```console
$ cargo rattle pack
cargo rattle: wrote tiny-0.1.0.zip (759 bytes)
  sha256: 988fe8332fb4ff57673225e499b78956ea88dd8690d0401fd23258222424c8ba
  upload it to a release, then: cargo rattle add <its-url>
```

The same files always give the same bytes, whatever their times and whatever machine packs them. So anyone can pack your commit and compare the hash. A second `pack` of this folder printed the same sha256.

Without a `Rattle.json`, `pack` makes one from a `rattle.toml` and a `BUILD.bazel`, so that an older repository can be packed. Package names there cannot have dashes.

## Test and time it

`test` and `bench` need a toolchain that this guide cannot give you in one line. Build the compiler first ([Rattle's README](../../rattle/README.md#building-from-source)).

```console
$ cargo rattle test                         # the rattle_test targets of a Bazel module, then tests/, then the doc tests
$ cargo rattle test --test api              # only the program tests/api.rt
$ cargo rattle run --example hello          # examples/hello.rt; --bin NAME runs src/bin/NAME.rt
$ cargo rattle test --doc --compiler DIR    # only the examples in /// comments
$ cargo rattle bench --compiler DIR         # the programs in benches/
```

- `test` looks for a `MODULE.bazel` above the current folder, finds the `rattle_test` targets and runs `bazel test`. A package with programs in `tests/` needs no module: each is built, run, and passes when it ends with status 0 ([the README](README.md#running-tests)). With neither it stops:

      cargo rattle: no MODULE.bazel in ... or above it: run this inside a Bazel module with Rattle crates (the stack/ crates run with stack/rattle.sh instead)

- Doc tests build each example with `rattle build --unproved`. `DIR` holds `rattle` and `std/`, and `$RATTLE_COMPILER` names it too. `cargo rattle toolchain link NAME DIR` and `toolchain default NAME` save typing it ([the README](README.md#toolchains)). Without either, the compiler is looked for as `build` looks for it. If there is none, the command says where to get one and exits 1. `--no-doc` leaves the doc tests out.

- `bench` times whole programs, `benches/NAME.rt` or `benches/NAME/main.rt`, with criterion's lines. Nothing is proved there. The README says what is measured and what is not.

A filter picks a test target, not a single test, because the test harness cannot run one test alone.

## Use a package

Say you have an archive with a URL and a hash. In the folder of your program, next to its `MODULE.bazel`, run:

```console
$ cargo rattle add file:///C:/work/tiny/tiny-0.1.0.zip
cargo rattle: added tiny 0.1.0
  sha256: 988fe8332fb4ff57673225e499b78956ea88dd8690d0401fd23258222424c8ba
  wrote the entry into Rattle.json; Bazel fetches the archive and checks the hash at build time, so nothing here has to be believed
```

`add` takes an `https://` or a `file:///` URL. It downloads the archive, checks its manifest and writes `Rattle.json`:

```json
{
  "packages": {
    "tiny": {
      "version": "0.1.0",
      "url": "file:///C:/work/tiny/tiny-0.1.0.zip",
      "sha256": "988fe8332fb4ff57673225e499b78956ea88dd8690d0401fd23258222424c8ba"
    }
  }
}
```

A name from the index does the same without a download: `cargo rattle add tiny` writes the entry of the newest version that is not yanked, and `cargo rattle add tiny@0.1.0` that of one version.

That file is also the lock file: a build reads nothing else, and it checks the hash. A new release by someone else cannot change your build. While you work on a package and its user together, give a folder instead of a URL. `cargo rattle add --path ../tiny` writes `"tiny": {"version": "0.1.0", "path": "../tiny"}`, in place of the entry that was there.

`cargo rattle add --git https://github.com/you/tiny --tag v0.1.0` takes a package from a git repository that has no archive to download. The entry holds the commit and a hash, so a later push does not change your build either. `cargo rattle build` fetches it; Bazel does not, so there, run `cargo rattle vendor` and use the entry that it prints.

`cargo rattle remove tiny` takes the entry out again, unless another listed package, or another member of the workspace, requires it.

Tell Bazel about the file once in `MODULE.bazel`, and list each package you use:

```python
crates = use_extension("@rattle//bazel:crates.bzl", "crates")
crates.from_file(file = "//:Rattle.json")
use_repo(crates, "tiny")
```

Then a package's crate is a dependency like any other, written `@PACKAGE//CRATE`:

```python
rattle_binary(
    name = "program",
    deps = ["@tiny//tiny", "@rattle//library/std"],
)
```

A working copy of all this, with a package that has two crates, is [`rattle/tests/packages`](../../rattle/tests/packages). `check.sh` there tests it and the refusals. Building `program` proves the package's crates from their source, like your own. The package's author is not believed.

**What to read before you trust a package.** Its contracts and `specs/`, not `proofs/`. A package with a weak `ensures` still builds and proves.

### See and pin what you have

All of these read local files. `metadata` and `tree` never download.

```console
$ cargo rattle tree
program (/work/app)
└── tiny v0.1.0

$ cargo rattle metadata --pretty    # the same graph as JSON, format_version 1
$ cargo rattle lock
cargo rattle: wrote Rattle.lock.json (1 package(s))
$ cargo rattle lock --locked
cargo rattle: Rattle.lock.json is up to date
```

`lock` writes what the archives say but `Rattle.json` does not: which packages each one `requires`. A build never reads `Rattle.lock.json`. It exists so that `--locked` can fail when it is out of date.

Vendor the sources, so that a build needs no network:

```console
$ cargo rattle vendor
cargo rattle: vendored tiny 0.1.0
...
{
  "packages": {
    "tiny": {
      "version": "0.1.0",
      "path": "vendor/tiny"
    }
  }
}
```

It copies each package into `vendor/`, after checking its hash and the index's rules for names. It prints, on standard output, the `packages` to put in place of the one in `Rattle.json`. A second run says `unchanged`. `--frozen` is `--locked` and `--offline`.

## Publish a package

The index is a Git repository, `openrattleorg/crates-index`, with one JSON Lines file for each package. Publishing is adding one line to one file, by pull request. A bot validates it and merges. Read [the RFC](../../rfcs/0554-package-index.md) for every rule. `cargo rattle` checks the same rules on your machine first, so that a refusal comes before the pull request.

1. **Upload the archive** that `pack` made, as an asset of a release of your repository. GitHub's own archive of a tag is not the same bytes and is refused. The URL looks like `https://github.com/you/tiny/releases/download/v0.1.0/tiny-0.1.0.zip`. The index takes archives only from the hosts in its `hosts.txt`: `github.com` to begin with.

2. **Check it.** Nothing is sent:

   ```console
   $ cargo rattle publish --url https://github.com/you/tiny/releases/download/v0.1.0/tiny-0.1.0.zip
   cargo rattle: wrote tiny-0.1.0.zip (759 bytes); upload exactly this file
   cargo rattle: publish tiny 0.1.0 (sha256 988fe83..., 759 bytes)
     ok    the record is valid, and is the one that the validator builds from the manifest in the archive
     ok    the names in the archive follow V5 (one top folder, nothing that Windows or Bazel reads otherwise)
     ok    the host github.com is in hosts.txt
     ok    the name tiny is free
     note  the first version of a name makes you its owner (you, id 1000001)
     ...
   The index file is packages/ti/tiny.json (a new file). Add these lines at its end:

   {"t":"owners","github":[{"id":1000001,"login":"you"}]}
   {"t":"version","vers":"0.1.0","url":"https://github.com/you/tiny/releases/download/v0.1.0/tiny-0.1.0.zip","sha256":"988fe83...",...}
   Nothing was sent.
   ```

   It needs a license (`--license`, or `license` in `rattle.toml`). `--description` and `--repository` are optional. `publish` also takes a `.zip` that `pack` made, or the URL of an uploaded archive. It learns your numeric GitHub id from `gh api user`, a read. Give `--owner ID=LOGIN` to work without `gh`. `--index FOLDER` checks against a checkout of the index.

3. **Send it.** The same command with `--submit` asks the URL for the archive, refuses if the bytes differ from the ones it hashed, and then, with your own `gh` login, forks the index, adds the line on a branch and opens the pull request. It prints those four steps before it takes the first. Or add the printed lines to the printed file yourself.

4. **Yank a bad version.** A yank is a new line, since no line of the index is ever changed. Locks that name the version keep building; `add` and `update` skip it:

   ```console
   $ cargo rattle yank tiny 0.1.0 "wrong sum for large numbers"
   $ cargo rattle yank tiny 0.1.0 --undo      # or: cargo rattle unyank tiny 0.1.0
   ```

   A yank prints its line and sends nothing unless you add `--submit`.

To bump a version, change `version` in `Rattle.json`, pack again and publish the new archive. An existing version never changes.

## Find and update packages

```console
$ cargo rattle search parser
$ cargo rattle update --dry-run
$ cargo rattle update              # moves each package to its newest compatible version
```

`search` reads `search.json` of the index's website, or a checkout of the index with `--index FOLDER`. `update` moves each entry of `Rattle.json` to the newest version that is not yanked and compatible with the one you have: the same first number, or the same first two while the first is 0. It writes `Rattle.json` and `Rattle.lock.json`. `--precise VERSION` sets one package, and `--dry-run` writes nothing. It never removes an entry. Both read the index; see the next section for what that gives today.

## Install a program

```console
$ cargo rattle install --path DIR          # DIR is a Bazel module with a rattle_binary
$ cargo rattle install --list
$ cargo rattle uninstall NAME
```

`install` builds a `rattle_binary` with `bazel build`, and copies the executable into `ROOT/bin`. `ROOT` is `--root`, else `$CARGO_INSTALL_ROOT`, else `$CARGO_HOME`, else `~/.cargo`. A proved program is proved by that build; `install` adds no way to skip a proof. Several programs in one module need `--bin NAME`. It records what it installed in `ROOT/.rattle-install.json`, and `uninstall` removes only what that file names.

## What is not there yet

| Missing | What happens today |
|---|---|
| `new`, `init`, `build`, `check`, `clean`, `doc` | Not commands. Write the folder by hand; build with Bazel or `rattle build --unproved` |
| Installing a package by name | `cargo rattle install tiny` is refused: `cannot install tiny from the index yet: a package archive holds crates and no build file ...`. Only `--path DIR` works. `--git` and `--registry` are not there |
| A package that needs another package | A manifest with `requires`, or a `deps` entry that names a crate of another package, is refused by `publish` and by `crates.bzl`, so no such package can be built. Only `std` and the crates of the package itself can be named |
| A filled index | On 21 December 2026 `openrattleorg/crates-index` held only a README, a license and a `CNAME`: no `config.json`, no `reserved.txt`, no package. So `search` and `update` with no `--index` find nothing, and `publish` without `--index` stops with `refused (reserved-invalid): the index has no reserved.txt`. `https://crates.openrattle.org/search.json` answered 404, and `search` said so: `refused (search-missing): ... Search a checkout of it with --index FOLDER` |
| `audit`, `review`, `owners` | Planned in the RFCs, not commands |
| Lock file in the build | A build never reads `Rattle.lock.json` |
| Test of one test | The unit is a Bazel target |
| `bench` of one call | A sample is one run of a whole program |
| `proof-status` as a proof | It prints the `proved` mark and the `[proof]` table of `rattle.toml`. It checks nothing |

Packages are unproved as shipped: a build proves them from their source on your machine, and the mark on a website would only be a statement by whoever runs it.

## Tests of the tool

```console
$ cd stack/cargo-rattle
$ python3 -m unittest discover -s tests -v
```

## Where to read more

- [README.md](README.md): every option and every rule, command by command.
- [`rfcs/0157-packages.md`](../../rfcs/0157-packages.md): the design, and the order of its steps.
- [`rfcs/0554-package-index.md`](../../rfcs/0554-package-index.md): the index, its validator and its bot.
- [`stack/README.md`](../README.md#packing-and-publishing-a-crate): which crates of `stack/` are packages.
- [`rattle/bazel/crates.bzl`](../../rattle/bazel/crates.bzl): the build side, which reads `Rattle.json`.
