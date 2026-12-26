# cargo rattle (command side)

The command half of [Rattle's package design](../../rfcs/0157-packages.md)
(RFC `0157-packages.md`). AlxcBTW's `rattle/bazel/crates.bzl` is the fetch
half: Bazel reads a package's manifest as data, checks the archive's sha256,
and proves the crates from their source. This is the other half — the tools an
author and a user run outside Bazel:

```console
$ cargo rattle new NAME         # start a package in a new folder (init: in this one)
$ cargo rattle run [-- ARGS]    # build the program with its dependencies, and run it
$ cargo rattle build            # build, with no proofs (also: check, clean)
$ cargo rattle pack [FOLDER]    # make NAME-VERSION.zip; print its sha256
$ cargo rattle add URL          # download, check sha256, write the dependency entry
$ cargo rattle add --git URL    # the same for a package of a git repository, at a commit
$ cargo rattle add NAME[@VERSION] # write the entry that the index has for a package
$ cargo rattle remove NAME...    # take dependencies out of Rattle.json, as cargo remove does
$ cargo rattle add --path DIR   # use a package's folder, in place of the entry of that name
$ cargo rattle proof-status     # render the verdict table: what proved what
$ cargo rattle metadata [FOLDER] # the package and its dependencies, as JSON
$ cargo rattle tree [FOLDER]     # print the dependency graph, as cargo tree does
$ cargo rattle lock [FOLDER]     # write Rattle.lock.json; --locked checks that it is current
$ cargo rattle vendor [PATH]     # copy every dependency's source into the repo, as cargo vendor does
$ cargo rattle tree -p NAME      # in a workspace: one member (also --workspace, --exclude)
$ cargo rattle bench [FILTER]    # time the programs in benches/, as cargo bench and criterion do
$ cargo rattle coverage [-- ARGS] # run the program and show which of its lines ran
$ cargo rattle coverage --test [-- WORDS] # the same for the #[test] functions
$ cargo rattle fuzz list|run|tmin   # feed the programs in fuzz/fuzz_targets/ generated inputs, as cargo fuzz does
$ cargo rattle publish [FOLDER] # check a package against the index's rules; print its entry
$ cargo rattle yank NAME VERSION REASON   # the entry that yanks a version (or --undo)
$ cargo rattle install --path DIR  # build a program of a Bazel module; put it in ROOT/bin
$ cargo rattle uninstall NAME      # remove a program that install put there
$ cargo rattle toolchain install|link|list|default|show|which|uninstall   # keep several compilers, choose one
```

Short names for commands, and other indexes than the public one, go in
[`.rattle/config.toml`](#settings).

New to packages? [GUIDE.md](GUIDE.md) goes from an empty folder to a published package, in order. This page is the reference. To go from a downloaded compiler to a running program, read [Start a program](#start-a-program).

## Install

The name follows Cargo's rule for extra commands: any program named
`cargo-NAME` on `PATH` runs as `cargo NAME`. Put `stack/cargo-rattle/cargo-rattle`
on `PATH` (or link it into `~/.cargo/bin`), then run `cargo rattle add URL`.
Without Cargo, run `cargo-rattle add URL` directly; both forms do the same.

**On Windows**, `cargo rattle` does not find the script. On Windows, Cargo looks
on `PATH` (and in `~/.cargo/bin`) for a file named `cargo-rattle.exe`, and only
for that: a `cargo-rattle.cmd`, `.bat` or `.py`, or the bare script, is not
found (`find_external_subcommand` in Cargo's `src/bin/cargo/main.rs`). This
folder ships no binary, so run the script with Python 3.11 or later:

```console
> python path\to\cargo-rattle add URL
> py -3 path\to\cargo-rattle pack
```

The first argument `rattle` that Cargo adds is optional, so these are the same
commands as `cargo rattle add URL` and `cargo rattle pack`. `add` takes
`file:///C:/dir/pkg.zip` as well as `https://` URLs.

Two files here shorten that. `cargo-rattle.cmd`, kept beside the script, runs it from a
Command Prompt as `cargo-rattle new hello` (it finds `python\python.exe` beside it, then `py`,
then `python`, in the folders of `PATH` only and never one under the current folder, which a cloned
project could fill; `launcher.rs` below does the same and skips empty and relative `PATH` entries). It cannot make `cargo rattle new hello` work, because Cargo does not find a
`.cmd`. For that, build `cargo-rattle.exe` from [`windows/launcher.rs`](windows/launcher.rs), a
one-file program of about 250 KB that starts the script:
`rustc --edition 2021 -O -C panic=abort windows\launcher.rs -o cargo-rattle.exe`. Put it and the script in the
same folder, on `PATH`. A Windows without Python needs one: either install it
(<https://www.python.org/downloads/>), or unpack the embeddable package of Python 3.11 or later
into a folder `python` beside `cargo-rattle.exe`, which both files look for first (10 MB).
Cargo itself is not needed for `cargo-rattle new hello`, only for `cargo rattle new hello`.

## Start a program

`new`, `init`, `build`, `run`, `check` and `clean` need no Bazel and no checkout of this
repository. They need the compiler as a package that anyone can download: a folder with `rattle`
(`rattle.exe` on Windows) and `std/`, the standard library already compiled
(`rattle/bootstrap/release.sh` makes them; the packages are `rattle-x86_64-linux.tar.gz` and
`rattle-x86_64-windows.zip`). Unpack it anywhere and:

```console
$ cargo rattle new hello
     Created binary (application) `hello` package
$ cd hello
$ cargo rattle run
   Compiling hello v0.1.0 (/home/you/hello)
    Finished `dev` profile target(s) in 0.32s
note: nothing was proved, so the program comes with no guarantee.
     Running `target/debug/hello`
Hello, Rattle! Twice 21 is 42.
```

`new` writes three files and nothing else: `Rattle.json`, `src/main.rt` (a function `double` with a
contract, and a `main` that calls it) and `.gitignore` (`/target`). `new PATH --lib` writes
`src/lib.rt` instead, and `init [PATH]` does the same in a folder that exists, keeping the files that
are there: without `--bin` or `--lib` it goes by `src/` (a lone `lib.rt` or `lib.rs` makes a
library, a lone `main.*` or neither file a program, both is refused). A package name is lowercase letters and digits, starting with a letter (`--name` gives one
when the folder's name is not).

**Which compiler.** Every command that builds something without Bazel looks for it in one way (`build`, `run`,
`check`, `test`, `coverage`, `bench` and `fuzz`). In this order: `--compiler PATH` (the folder, or its `rattle`), `$RATTLE_COMPILER`,
a [toolchain](#toolchains) that you chose, the `rattle` on `PATH` (with `std/` beside it,
also through a link), then an unpacked package called `rattle-x86_64-linux` or `rattle-x86_64-windows`
beside this script, in `~/.rattle`, in `~/Downloads` or in `~`. A zip that was unpacked twice
(`rattle-x86_64-windows\rattle-x86_64-windows`) is found too. `$RATTLE_STD` names another `std/`.
The current folder and the folders above it are never searched, and neither is an empty or relative
entry of `PATH` (on Windows the system's own search would take a `rattle.exe` from the current
folder): whoever clones a project must not start a compiler that lies in it. If a package does lie
there, the command does not start it and names the exact `--compiler` line to use if you trust it.
With no compiler at all it says where to get one and stops. The compiler folder is only read, so it
may be read-only.

**The manifest** is the `Rattle.json` that `pack` reads:

```json
{
  "name": "app",
  "version": "0.1.0",
  "crates": {
    "app":       {"path": ".", "deps": ["std", "app_greet", "app_shout"]},
    "app_greet": {"path": "crates/app_greet", "deps": ["std"]},
    "app_shout": {"path": "crates/app_shout", "deps": ["std", "app_greet"]}
  }
}
```

A crate with `src/main.rt` (or `.rs`) is a program, one with `src/lib.rt` a library, and a crate
has one of the two. More programs need no entry: see "Several programs, examples and tests". A name in `deps` is a crate of the standard library or another crate of the
project, which is built before the crates that need it, and a circle is refused. A manifest may also
have `packages` (see `add`), each with a `path`, a `url` and `sha256`, or a `git` address, `commit` and `sha256`: the crates of those packages
are crates of the project, by their names. An archive is checked as `vendor` checks it, unpacked into
`target/packages/NAME-VERSION`, and kept beside that folder. Nothing there is trusted: each build
checks the archive's `sha256` against the entry and the folder against the archive, and fetches or
unpacks again what differs (`--offline` forbids to fetch). Bazel
refuses a manifest that has both `crates` and `packages`, so a package that uses `packages` this way is
built here and not by `rattle_binary`; Bazel and these commands do not read each other's files.

**Archives from a folder.** `build`, `run`, `check` and `coverage` take `--archives DIR`, as `vendor`
does. An archive that lies in `DIR` as `NAME-VERSION.zip` is used, and not downloaded. It has to pass the
checks of a downloaded one, and one that fails them stops the build: no download replaces it. So with
`--offline --archives DIR` you can build with a package before its archive is uploaded. An archive that
`DIR` lacks is downloaded, or refused with `--offline`. `test` has neither option: the programs of `tests/`
use what a build left in `target/packages`, and what is not there is downloaded. `bench`, `fuzz` and the
doc tests cannot use the crates of other packages at all.

**Build.** `build` makes every program (`--bin NAME` one, `--lib` the libraries) in `target/debug`,
or `target/release` with `--release`, which passes `-O3` (not on Windows: the Windows compiler has
only its baseline generator and refuses `-O3`, so `--release` stops there before it starts). A program
is one `rattle build --unproved` of the program and the crates below it; the standard library is not
compiled again. The output is written under a temporary name and moved into place, so a build that is
stopped leaves no half of a program, and a build that fails leaves the old one. A build whose sources
(every file below each crate's `src/`), compiler, standard library, options and `deps` are the ones of the last
build is not run again: the second `cargo rattle run` prints no `Compiling`. What counts is the whole
command line of the compiler, but for `-j`, which changes no output. So a crate that loses a dependency
is built again, and refused if its source still names it, as in an empty `target`. A file that you save
while a command runs counts for the next one, which builds its crate and those above it. This counts only for what
your own builds made and nobody changed since: each record in `target` is sealed with a key that the
first build puts in `~/.rattle/build-key`, so a `target` that came with a project, or from another
computer, is built again. Where that key cannot be kept, every build runs. The compiler's own
`--incremental` is a process that keeps running and builds again for each line it reads, and a build
that ends has no use for it. A library is built by the compiler's steps (`interface`, `bodies`,
`object`) into `target/debug/NAME.rti` and its companions. `check` runs `interface` and `bodies` only,
into `target/check`: it reads the code and checks its types, which is what a type error needs, and
makes no program. A crate may name the same crates there as in `build`. `clean` removes `target` (`--release`: only `target/release`) and says how much; a
`target` that is a link is unlinked and what it points to is left alone.

**Several programs, examples and tests.** As Cargo does, the commands find these in the package's folders,
with no entry in the manifest:

| File | What it is | Command |
|---|---|---|
| `src/bin/NAME.rt` | another program | `run --bin NAME`; `build` makes them all |
| `examples/NAME.rt` | a program that shows how to use the package | `run --example NAME`, `build --example NAME` or `--examples` |
| `tests/NAME.rt` | a program that tests the package from outside | `test`, or `test --test NAME` |
| `benches/NAME.rt` | a program to time | `bench` |

`NAME/main.rt` works too, and so does `.rs`. Another folder there (`tests/common/mod.rt`) is a module that
they can share. Each is a crate of its own with a `main`: it names every library of the package, and the
crates in the `deps` of the package's crates, and sees only what those make `pub`. A crate in `test_deps` is
for `tests/` and `examples/` alone, like Cargo's `dev-dependencies`: the package's libraries and programs
cannot name it, and `build` does not build it. (`bench` and the doc tests do not read `test_deps` yet.) Its program goes to
`target/debug/NAME`, `target/debug/examples/NAME` or `target/debug/tests/NAME`. The package still needs a
crate with `src/lib.rt` or `src/main.rt`. Two programs with one name are refused. `src/bin/` is left alone
when the crate has a module `bin` (`src/bin.rt` or `src/bin/mod.rt`). These folders of a dependency are not
read. Bazel does not read them either: a program that is to be proved needs a `rattle_binary`.

**Links.** A project from somewhere else can bring links, so no command writes through one below the
project's folder (`target`, `Rattle.json`, `Rattle.lock.json`, `vendor` and so on): it stops and names the
link. To build on another disk, name the folder with `--target-dir`. `pack` refuses a link in the package,
and a build refuses a link or a pipe among the sources.

**A program that calls the C library** (an `unsafe extern "C"` block, as `getpid` or `__errno_location`)
cannot be linked by the compiler alone: it needs an image, a program with the C library in it, which the
Bazel rules make with the system's linker. `build` and `run` do the same steps when `cc`, `gcc` or
`clang` is in `PATH`, and only for such a program: the compiler's own `build` step runs first, and only
its refusal (`needs an --image`, or at `-O3` `calls a function that no object defines`) starts the longer
way, so every other program is built exactly as before. The longer way is `interface`, `bodies` and
`object` for each crate (at `-O3` with `--release`, so a release build is optimized like any other),
`imports`, the C compiler on its output with `-lc`, and `link --unproved --image`. It says `Linking`
with the name of the C compiler and of the function that made it necessary, and the note that nothing
was proved. The C compiler is looked for as the Rattle compiler is: only in the absolute entries of
`PATH`, never in the project's folder. With none, the build stops with a message that says what is
missing and how to install it. Only libc is linked: another C library (`-lsqlite3`) and a C source file
need a place in `Rattle.json`, which is not decided, so a program that needs one stops in the C linker,
and the message says so. A program of `examples/` or `tests/` is linked in the same way; `bench`, `fuzz` and
doc tests have no such step yet, and Windows has
none for `build` (the message says so).

**Nothing is proved.** The compiler packages hold no proofs of the standard library, so every build is
`--unproved`: no contract is checked, and the compiler has no way to say otherwise. After each build the
command says so in one line (`-q` keeps that line). The compiler's own
note about that is dropped, so the line is said once. The compiler is the same program that proves; what
it lacks here is the proofs of the library and the logic (`rattle theorem` stops with `needs
--logic-hashes`), and a package has no mark that says so, so there is nothing to test for. A proved
build is the Bazel route (`rattle_binary`, `bazel build`).

**Exit status and Ctrl+C.** A failed build exits with 101, a refusal before it (no manifest, a bad name,
no compiler) with 1, and `run` with the program's status, after `error: process didn't exit successfully:
...` and a status or signal as Cargo words it (a signal gives 101). Ctrl+C during a build stops the
compiler, removes the half of a program and exits with 130. During a run it reaches the program, which
decides, and the command ends with the program. No command uses a shell; a path with spaces or letters
outside ASCII is one argument. The compiler splits `NAME=ROOT,DEPENDENCY` at commas, so a crate's root file with a comma in its path
(counted from the project's folder) is refused.

Not yet: other C libraries and C sources for a program that calls foreign code, `fix`, `--features`, a build of a program
and a library in one crate, a cache across crates (each build compiles the crates below the program
again; for a small program that is 0.3 seconds), and a dependency's `requires`.

A package is a `.zip` of source files with a manifest, `Rattle.json`, at the
root of its one top folder. Nothing in it runs when it is fetched.

## Add

`cargo rattle add` writes one entry into the `packages` of `Rattle.json` in the current
folder (it makes the file if there is none). It takes a URL, a name, a folder (`--path`, see
"Replacing a dependency") or a git repository (`--git`).

- **A URL** (`https://` or `file:///`): it downloads the archive, takes its sha256, reads
  the manifest inside, and writes the entry for that package and version.
- **A name** from the index, `NAME` or `NAME@VERSION`: it reads the package's file in the
  index (`--index`, a folder or an address, as for `search` and `update`) and writes the
  entry that the record gives, `version`, `url` and `sha256`. With no version it takes the
  newest that is not yanked. Nothing is downloaded: `vendor` and the build check the archive
  against the record's sha256. A yanked version that you name is added with a warning. A
  package that the index lacks, a version it lacks, and a package with every version yanked
  are refused, and nothing is written. If the record has `requires`, a note names them and
  `cargo rattle update` adds what is missing.

```console
$ cargo rattle add tiny
cargo rattle: added tiny 0.1.1, from the index
  sha256: d19c...
```

- **A git repository**, `--git URL [NAME]`, for a package that has no archive: the newest commit
  of its default branch, or that of `--branch NAME` or `--tag NAME`, or `--rev COMMIT` (7 or
  more digits, or a ref by its full name, like `refs/pull/1/head`). The package is looked for by
  its `Rattle.json` in every folder, as `cargo add --git` does; with several, give its `NAME`.

```console
$ cargo rattle add --git https://github.com/you/tools --tag v0.1.0 tiny
cargo rattle: added tiny 0.1.0 (https://github.com/you/tools#4f0c2a91d3be (crates/tiny))
  sha256: 988f...
```

The entry is `{"version", "git", "commit", "folder", "sha256"}` (no `folder` for the root). In
Cargo the manifest names the branch and `Cargo.lock` the commit; `packages` is the lock, so it has
the commit, and a later push changes nothing. `cargo rattle update` leaves it as it is: run `add
--git` again to move it. The `sha256` is that of the archive that `pack` makes of that folder in
that commit, so `build`, `lock` and `vendor` check it as they check any archive, and an archive in
`--archives DIR` is used without git. A build with Bazel fetches nothing from git (`crates.bzl`
takes a `path` or a `url`): there, `vendor` copies the package into the project.

The repository is not trusted. None of its files is checked out: they are read from git's store
byte for byte, so no hook, filter, line-end setting or `export-ignore` of it has an effect, and a
link or a submodule inside the package is refused. An address is `https://` or `file:///`. One with
a user name or a token in it is refused, since it would be written into `Rattle.json`: git's own
credential helper signs you in, and git never asks for a password here. `git` has to be on `PATH`.

## Why this crate exists first

`cargo rattle add` took only a URL at first, because there was no index (issue #405's
job). The fetch half already ships in `crates.bzl`; the command half has no
home, and without it a package author has no way to produce the archive Bazel
expects. Landing it under `stack/` keeps the two halves of one design together.

## Replacing a dependency

```console
$ cargo rattle add --path ../tiny
cargo rattle: added tiny 0.1.1 (../tiny)
  it replaces tiny 0.1.0 (https://github.com/you/tiny/releases/download/v0.1.0/tiny-0.1.0.zip) for every package that uses it
  to go back: cargo rattle add https://github.com/you/tiny/releases/download/v0.1.0/tiny-0.1.0.zip
  a build reads the folder as it is: there is no sha256 to check
```

`cargo add --path` adds a folder, and `[patch]` puts one in place of a dependency anywhere in
the graph. Here one command does both, because `packages` of `Rattle.json` is the list for the
whole graph: a package has one entry, whoever uses it. So there is no `[patch]` table. The
folder needs its own `Rattle.json`, with `name`, `version` and `crates`, and the entry holds the
path from the program's folder. A fork is replaced the same way: clone it and give its folder.
The version is the folder's, and `cargo rattle tree` shows the graph with it. Do not commit such
an entry unless the folder is in the repository too. In a workspace, which has one version of each
package, a folder is refused for a package that is new in this member while another member takes it
from somewhere else. Members that share a package replace it in turn: the command names those that
still have the old entry.

## Publishing to the index

The package index ([rfcs/0554-package-index.md](../../rfcs/0554-package-index.md)) is a
Git repository, `openrattleorg/crates-index`, with one JSON Lines file for each
package. Publishing is adding one line to one file. `publish` and `yank` make that
line and check it, on your machine, by the rules that the index's validator
(`.github/scripts/crate_index.py`) applies to the pull request, so that a refusal
comes before the pull request and not after it.

```console
$ cargo rattle publish --url https://github.com/you/http/releases/download/v0.1.0/http-0.1.0.zip --license Apache-2.0
cargo rattle: wrote http-0.1.0.zip (48211 bytes); upload exactly this file
cargo rattle: publish http 0.1.0 (sha256 53d6..., 48211 bytes)
  ok    the record is valid, and is the one that the validator builds from the manifest in the archive
  ...
{"t":"owners","github":[{"id":1000001,"login":"you"}]}
{"t":"version","vers":"0.1.0","url":"https://github.com/you/http/...","sha256":"53d6...","size":48211,...}
Nothing was sent.
```

1. `cargo rattle publish` packs the folder (as `pack` does) and prints the entry. It
   needs `--url`, where the archive will be uploaded (a release asset: not GitHub's
   archive of a tag), and a license (`--license`, or `license` in `rattle.toml`).
   `--description` and `--repository` are optional. Without `--url`, the URL of a
   `github.com` `--repository` gives the release asset of this version.
2. Upload the archive it wrote. The same folder packs to the same bytes, so what you
   upload is what `publish` checked.
3. `cargo rattle publish --submit` (same arguments) asks the URL for the archive,
   refuses if the bytes are not the ones it hashed, and then, with your own `gh`
   login, forks the index, adds the line on a branch and opens the pull request.
   It prints those four steps before it takes the first. The bot then validates and
   merges. By hand, you add the printed line to the printed file yourself.

`publish` takes a folder, a `.zip` that `pack` made, or (as the RFC writes it) the
`https://` URL of an uploaded archive, which it downloads. `yank NAME VERSION REASON`
and `yank NAME VERSION --undo` (or `unyank NAME VERSION`) make the `yank` and
`unyank` records the same way. Nothing is ever sent without `--submit`; the only
other thing that calls `gh` is `gh api user`, a read, to learn your numeric id. Give
`--owner ID=LOGIN` to work without `gh`.

The index is read from `--index`: a folder (a checkout of the index repository) or an
address (default: the `main` of the repository on `raw.githubusercontent.com`). A folder
that is not there is refused (`index-missing`) before any file of it is looked for. What
is checked: the record's every field (version, URL spelling, sha256, size 22 bytes to
32 MiB, crates named after the package, `requires`, `rattle`, description, SPDX
license, repository); the manifest's keys; the names in the archive (V5: one top
folder, no `..`, no Windows device or Bazel file name, depth and length); the host of
the URL against `hosts.txt`; the name against `reserved.txt` and, for a folder index,
against the other names (V2); that the version is new, and that you are an owner of an
existing package; that each `requires` exists and is not yanked (but a manifest with `requires`, or a
`deps` entry naming a crate of another package, is refused for now: `crates.bzl` refuses
both until step 3 of the RFC for packages, so no one could build the package). What only the bot
can check is left to it, and `publish` says so: the contents of the zip beyond its
names, a name's likeness to others when the index is an address, and what the URL
serves for the bot.

## Remove

```console
$ cargo rattle remove NAME... [-p MEMBER] [--dry-run] [--archives DIR]
```

`remove` takes packages out of the `Rattle.json` in this folder, as `cargo remove` does:
each `NAME` out of `packages`, and out of the program's own `requires` if it is there. It
reads local files only.

```console
$ cargo rattle remove http
cargo rattle: removing http from `packages`
cargo rattle: note: no listed package requires ascii any more; if you do not use it either, remove it too
cargo rattle: wrote Rattle.json
  take it out of `use_repo` in MODULE.bazel and out of `deps` too, if it is there
```

- **All or nothing.** If `Rattle.json` lists one `NAME` nowhere, the command says so and
  writes nothing.
- **A package that another one needs stays.** `packages` holds the whole closure, not only
  what you use yourself, and Bazel stops the build when a required package is not listed. So
  `remove ascii` is refused while `http` requires it, and `remove http ascii` is not. When
  `ascii` is in your `requires` too, that line goes and the entry stays, as Cargo keeps such
  a package in `Cargo.lock`. The same holds for what another member of the workspace needs, since
  all members have one lock: `remove -p one tiny` is refused while the member `two`, or a package that
  it lists, requires `tiny`, unless `two` lists `tiny` itself.
- **What a package requires** comes from its own manifest when that is on this machine (a
  `path`, a `file:///` archive, or one in `--archives`), and else from `Rattle.lock.json`.
  When neither knows, the command removes what you named and warns that it could not check.
- **`-p MEMBER`** picks the workspace member to change. At the root of a workspace it is
  needed, since the root lists no packages.
- **`--dry-run`** prints what would change and writes nothing.

Unlike Cargo, it does not write the lock file, as `add` does not: run `cargo rattle lock`.
It does not remove what nothing needs any more, because a program without `requires` does not say
which packages it uses itself. The note suggests only dependencies of removed packages that
neither the program's `requires` nor any remaining package lists. If any remaining package's
dependencies are unknown, the command warns and skips the suggestion. `--dev`, `--build` and `--target` are
not there, because the manifest has no such tables. `MODULE.bazel` and `BUILD` files are not read.

## Metadata

`cargo rattle metadata [FOLDER]` prints one line of JSON about the package or program in
`FOLDER` (default: `.`), the way `cargo metadata --format-version 1` does for Cargo. It
reads local files only and never opens a connection. `--pretty` indents the JSON.

```console
$ cargo rattle metadata --pretty
{
  "format_version": 1,
  "root": {"manifest_path": "/work/app/Rattle.json", "package": null,
           "dependencies": [{"name": "http", "req": "0.1.0", "found": true, "compatible": true}]},
  "packages": [
    {"name": "http", "version": "0.1.0",
     "source": {"kind": "url", "url": "https://.../http-0.1.0.zip", "sha256": "932c..."},
     "status": "not-fetched", "local_path": null, "crates": null, "dependencies": null}
  ],
  "problems": []
}
```

- `format_version` is 1. A field is added without a new number; a field is renamed or
  dropped only with a new one.
- `root.package` is the folder's own `name`, `version`, `crates`, `rattle` and `requires`
  when its manifest has them (a package, or a `rattle.toml` that `pack` can turn into
  one), and `null` for a program that only lists `packages`. `root.dependencies` are the
  names in `requires`; with no `requires`, every package in `packages`.
- `packages` is the program's `packages`, sorted by name: `name`, `version` and `source`
  (`url` and `sha256`, or the `path` as written) are exactly the entry. The RFC says that
  `packages` is the lock file, so the dependency graph is one list, and each package's
  `dependencies` name the others by `requires`, with `found` (the name is in `packages`)
  and `compatible` (the listed version meets the requirement by the RFC's rule: same first
  number, or same first two when it is 0; `null` when a version is not three numbers).
- **A package's own manifest is not in its entry, only in the archive.** So the command
  does not download: `status` says what it could read. `path`: the folder's `Rattle.json`
  was read. `archive`: an archive was found here (a `file:///` URL, or `NAME-VERSION.zip`
  in the folder of `--archives DIR`), its sha256 is the entry's, and its manifest was
  read; `local_path` is that file. `not-fetched`: no archive here, so `crates` and
  `dependencies` are `null` (unknown, not empty). `sha256-mismatch`: an archive was there
  with another hash, and it is not read. `unreadable`: the archive, folder or entry is
  broken, or its manifest names another package or version. `problems` says what.
- There is no flag to download. `pack` and `add` already tell you the hash; Bazel fetches
  and checks the archives at build time.

## Tree

`cargo rattle tree [FOLDER]` draws the dependency graph that `metadata` reads, with the
lines of `cargo tree`. It takes the same `FOLDER` and `--archives DIR`, reads local files
only, and never downloads.

```console
$ cargo rattle tree --archives ~/.cache/rattle
app v1.2.3 (/work/app)
├── http v0.1.0
│   ├── ascii v0.2.1 (manifest not available: not fetched)
│   └── core v0.1.0
└── web v0.2.0
    └── core v0.1.0 (*)

(*) package tree already displayed
```

- The roots are the same as `metadata`'s `root.dependencies`; each package's children are
  its `requires`, in name order. A package that was opened above is marked `(*)` and not
  opened again, as `cargo tree` does; a cycle ends at that mark. A package with no
  dependencies is never marked.
- A package whose own manifest is not on this machine is a leaf, and the line says why:
  `(manifest not available: not fetched)`, or the archive's hash is wrong, or it can't be
  read. That leaf does not mean that it has no dependencies. Put the archive in the
  `--archives` folder as `NAME-VERSION.zip` to open it.
- `(needs 0.2.0)` after a package means that the listed version does not meet the
  requirement, and `NAME (not in packages)` that a requirement names no listed package.
  Bazel stops the build on both; `tree` shows them.
- `--charset ascii` draws with `|--` and `` `-- ``. Without it, the boxes are used when the
  output can show them, and ascii when it cannot (some Windows consoles).

## Lock

`packages` in `Rattle.json` already pins each package by version and sha256, and a build
reads nothing else (the RFC for packages: "`Rattle.json` is the lock file as well"). It
cannot hold more, because `crates.bzl` refuses every other key. What it lacks is what only
the archives say: which packages each one `requires`. `cargo rattle lock [FOLDER]` writes
that into `Rattle.lock.json` beside the manifest, so that the dependency graph, and the
check that it is met, need no archive. **A build never reads the lock file**, so a wrong
one cannot change a build; it can only make `--locked` refuse.

```console
$ cargo rattle lock
cargo rattle: wrote Rattle.lock.json (2 package(s))
$ cat Rattle.lock.json
{
  "format_version": 1,
  "requires": {},
  "packages": [
    {
      "name": "core",
      "version": "0.1.0",
      "source": {
        "kind": "url",
        "url": "https://example.org/core-0.1.0.zip",
        "sha256": "4c99..."
      },
      "requires": {}
    },
    {
      "name": "http",
      "version": "0.1.0",
      "source": {
        "kind": "url",
        "url": "https://example.org/http-0.1.0.zip",
        "sha256": "7592..."
      },
      "requires": {
        "core": "0.1.0"
      }
    }
  ]
}
$ cargo rattle lock --locked
cargo rattle: Rattle.lock.json is up to date
```

- **When it is written.** Only by `lock`, as `cargo generate-lockfile` does; `add` does not
  touch it, so after an `add`, `lock --locked` says what is new and `lock` writes it.
  The file is JSON because the manifest is, and sorted, so that a second run writes
  nothing (`unchanged`).
- **What it holds.** `packages`: each package of the manifest, by name, with `version`,
  `source` (`{"kind": "url", "url", "sha256"}`, `{"kind": "path", "path"}` or `{"kind": "git", "git",
  "commit", "folder", "sha256"}`, as the entry
  has it) and `requires` (name to least version, from the package's own manifest). Top
  level `requires` is the program's own, when its manifest has one.
- **What `lock` checks.** Each archive is taken as `vendor` takes it (a `file:///` url, else
  `--archives DIR`, else a download; `--offline` allows none) and its sha256 has to be the
  entry's. Then every `requires`, the program's and each package's, has to be met the way
  the build meets it: the package is in `packages`, with the same first number (or first two
  if that is 0) and at least the version asked. If any package fails, nothing is written and
  every failure is listed.
- **`--locked`** writes and downloads nothing. It fails unless the lock file is the one that
  `lock` would write from the manifest: a package added, removed, with another version,
  url, sha256 or `path`, another `requires` of the program, or a lock file that is missing,
  not JSON or not of `format_version` 1. For a package whose archive is not on this
  machine it takes `requires` from the lock, which is safe because the sha256 fixes the
  archive, and the sha256 is compared. An archive that is here (a `file:///` url,
  `--archives`) or a `path` folder is read, and has to agree.
- **`--offline`** (on `lock`): no download. An archive that is not here is answered by the
  old lock file if that has the same version and sha256, else it is an error naming the
  package.
- **Not done.** `update` (taking newer versions) and `audit`; `--locked` on commands other
  than `lock` and `vendor`; reading the lock file in Bazel, which would change `crates.bzl`.
  Feature flags are not part of this. For a workspace, see "Workspaces" below.

## Vendor

`cargo rattle vendor [PATH]` copies the source of every package in the `packages` of
`Rattle.json` into `PATH` (default: `vendor`), one folder for each package, so that a build
needs no network. It does what `cargo vendor` does: the folder is written, the messages go
to stderr, and what to change in the build goes to stdout.

```console
$ cargo rattle vendor
cargo rattle: vendored core 0.1.0
cargo rattle: vendored http 0.1.0
{
  "packages": {
    "core": {"version": "0.1.0", "path": "vendor/core"},
    "http": {"version": "0.1.0", "path": "vendor/http"}
  }
}
cargo rattle: vendored 2 package(s) into /work/app/vendor; put the `packages` printed on
stdout in place of the one in Rattle.json, and the build needs no network
```

- **Using it.** Cargo prints a source replacement for `.cargo/config.toml`. Rattle needs
  none, and a build reads no settings: `crates.bzl` already builds a package from a `path`, so the printed `packages`
  names each vendored folder by `path` (from the folder of `Rattle.json`), and you put it in
  place of the `packages` of `Rattle.json`. Bazel then fetches nothing. `path` entries are
  printed as they were.
- **What is checked, before anything is written.** Each archive must have the entry's
  `sha256` (a mismatch is refused, and so is a wrong archive in `--archives`, which is not
  replaced by a download), and it must pass the rules `publish` applies: one top folder
  `NAME-VERSION`, names that no system reads differently, no link, a manifest with that name
  and version. All packages are checked and unpacked in a scratch folder first, and the
  command lists every package that failed. If one did, the vendor folder is not touched.
- **Where an archive comes from.** A `file:///` url; else `NAME-VERSION.zip` in `--archives
  DIR`; else a download from the `https://` url, as `add` does. `--offline` allows no
  download, and a missing archive is then an error that names the package.
- **`.cargo-checksum.json`.** Each vendored folder gets the file that `cargo vendor` writes:
  `{"files": {"src/lib.rt": "<sha256>", ...}, "package": "<sha256 of the archive>"}`, with
  the sha256 of every file in the folder (without this file) and that of the archive. It
  marks the folder as written by `vendor`: only such a folder is ever replaced or removed.
  The build ignores it (`crates.bzl` reads only a crate's `src`, `specs`, `lemmas` and
  `proofs` folders).
- **A second run** makes the folder match the program. A folder whose files, and whose
  `package`, are the archive's is `unchanged` and not written; one that differs (an edit, a
  new version) is `updated`, and gets exactly the archive's files. A folder with that file
  that no entry names, and no `path` entry points into, is `removed`, as `cargo vendor`
  deletes what it did not write; `--no-delete` keeps it. Anything without the file is never
  touched: if `PATH/NAME` exists without it (a folder or a file of yours, `vendor .` next to
  a `src/` folder), that is an error, it is listed with the others, and nothing is written.
  Running it again on the `packages` it printed removes nothing.
- **`--locked` and `--frozen`.** `--locked` refuses, before anything is written, unless
  `Rattle.lock.json` agrees with `Rattle.json` (see Lock). `--frozen` is `--locked` and
  `--offline`.
- **Not done.** `--versioned-dirs` (a program lists one version of a package, so the
  folders are named by package), `--sync` and `--respect-source-config` have nothing to
  act on yet.

## Update

```console
$ cargo rattle update [NAME...] [--precise VERSION] [--recursive] [--dry-run] [--manifest-path FILE] [--index INDEX]
```

`update` takes newer versions of the packages in the `packages` of `Rattle.json` and
writes `Rattle.lock.json` again. `Rattle.json` is the lock that a build reads (the RFC
for packages: "`Rattle.json` is the lock file as well"), so the entries that move are
rewritten there: `version`, `url` and `sha256`, as the index's record gives them. Every
other key stays, and the file is written as `add` writes it (two-space indent). What a
version requires is read from the index, whose records hold `requires` from the archive's
own manifest, so no archive is downloaded.

```console
$ cargo rattle update
cargo rattle: adding ascii 0.2.0
cargo rattle: updating http 0.1.0 -> 0.1.1
cargo rattle: wrote Rattle.json
cargo rattle: wrote Rattle.lock.json (2 package(s))
```

It follows `cargo update` where it can:

- **The bounds** are those of the RFC: a version is within them when it is compatible with
  the one in the entry, which is the same first number, or the same first two while the
  first is 0, and not older. Without `NAME`, every package goes to the newest such version
  that is not yanked. A newer version outside the bounds is named, and left to you: change
  `requires` and the entry by hand, as for a breaking update in Cargo.
- **With `NAME`**, only those packages move. Another package moves only when a package that
  moves needs it (a `requires` that its version does not meet), and then to the least
  version that meets it, as the RFC's minimal version selection says, not the newest. A
  package that nobody lists yet is added the same way. Cargo does the same: "Its transitive
  dependencies are updated only if SPEC cannot be updated without them."
- **`--recursive`** moves what `NAME` needs to its newest too.
- **`--precise VERSION`** sets one package to one version, newer or older, within the
  bounds. A yanked version is allowed, with a warning, as in Cargo.
- **`--dry-run`** prints what would change and writes nothing.
- **A version is skipped** when what it requires cannot be had within the bounds (a
  package that is fixed, a first number that would change, or a package that the index
  lacks). The next older version is tried. If nothing fits, `update` refuses, names the
  requirement, and writes nothing.

Where it differs, and why:

- It never removes an entry. Cargo drops a package that nothing needs from `Cargo.lock`,
  but a program that lists no `requires` needs all of its `packages`, so here the entry
  stays and a note names it.
- A `path` package, a package that the index does not have, and an entry whose `sha256` is
  not the index's for its version are left as they are, and the line says why. `cargo rattle audit`
  (planned in the RFC) is for the last one.
- A yanked version that is locked is kept and never moved to another yanked one.
- There is no `--workspace`, `--locked`, `--offline` or `--frozen`. Path packages and members
  never move, so `--workspace` would have nothing to do, and `--index` may be a folder, which
  needs no network. `-p NAME` is the spelling of `cargo update -p`: it means the dependency
  `NAME`, as the positional `NAME` does. In a workspace, `update` changes the packages of every
  member (see "Workspaces").

## Settings

```toml
# .rattle/config.toml
[alias]
up = "update --dry-run"                  # cargo rattle up
find = ["search", "--registry", "work"]  # or a list, when an argument has a space

[registries.work]
index = "../work-index"                  # a folder, or an https:// address

[registry]
default = "work"                         # used when there is no --index or --registry
```

As Cargo does with `.cargo/config.toml`, `cargo rattle` reads the file of the folder you are
in, of every folder above it, and of your home folder. The nearest file wins, key by key. A
relative `index` starts at the folder that holds `.rattle`. A file that is not TOML, or a value
of the wrong type, ends the command; a key that is not read gets a warning.

- **Aliases** stand for a `cargo rattle` command and its arguments, never for a program of the
  system. What follows the alias is kept. An alias may use another alias; one that goes round
  is refused. A real command always wins, so an alias cannot change what `publish` does. A settings
  file can come with a project, so an alias from any file but the one of your home folder may not
  name a place outside the folder you are in, `--compiler` or `--submit`, nor stand for `install`,
  `uninstall` or `toolchain`. What you type after the alias is not limited.
- **Registries** are other indexes, in the form of the public one (a checkout of it is one).
  `publish`, `yank`, `unyank`, `search` and `update` take `--registry NAME`. `--index` beats
  the default, and the two flags together are refused.
- **`--submit` works for the public index only.** With another registry, by flag or by default,
  it is refused before anything is read or sent, so a private package is not shown to everyone.
  Without `--submit` you get the line to add to your index.

A command reads one index: a dependency cannot say which registry it is from, because
`Rattle.json` has no key for it. There are no tokens. A build reads no settings: it takes the
`url` and `sha256` of `Rattle.json`.

## Search

```console
$ cargo rattle search [QUERY...] [--limit N] [--index INDEX | --registry NAME]
$ cargo rattle search parser
http = "0.1.1"    # An HTTP/1.1 parser
```

`search` lists the packages whose name or description has every word of `QUERY`, ignoring
case, the best match first: the name that is the query, then names that start with it, then
names that have it, then the rest, and by name within each. Each line is `name = "version"`,
the newest version that is not yanked (the one `add` would pick), and the description after
a `#`. A package whose every version is yanked is shown with its newest and `(yanked)`.
Nothing found prints a line on stderr and exits 0. Text from the index is cleaned before it
is shown: a character that no record may hold becomes `?` or U+FFFD, so a description cannot
move the cursor.

Where it follows `cargo search`: the output, `--limit` (10 by default, at most 100) and
`--index`. Where it differs, and why:

- **The index cannot be listed over HTTPS.** Its files can only be asked for by name (RFC,
  "Reading it"). For an address, `search` reads the `search.json` that the site builder
  (`.github/scripts/crate_site.py`) writes: one folder above `index/`, or beside the index
  files when they are at the top of the site. The default is `https://crates.openrattle.org/index/`,
  so `https://crates.openrattle.org/search.json`. When that file is not served, `search`
  says so and names the way out: `--index FOLDER`, a checkout of the index, which is read
  package file by package file and needs no network.
- **The search is by words in the name and the description**, done here, not by a server
  (the RFC has none). There are no keywords or categories in a record.
- **`search.json` is not trusted**: it is at most 4 MiB, each entry has to have the form that
  the builder writes, and one that does not ends the command.
- A value of `--limit` outside 1 to 100 is refused.

## Workspaces

A workspace is several programs and packages that share one lock file. The root is a folder
whose `Rattle.json` has the key `workspace`, as Cargo's root has `[workspace]`:

```json
{"workspace": {"members": ["apps/*", "libs/core"], "exclude": ["apps/old"]}}
```

Each member is a folder with a `Rattle.json` of its own: a program with `packages`, or a
package with `name`, `version` and `crates`. That file is the one that Bazel reads, so it
is not changed. `Rattle.lock.json` is written once, at the root, for all members.

```console
$ cargo rattle lock                 # at the root, or in any member: the lock is the root's
cargo rattle: wrote Rattle.lock.json (2 package(s))
$ cargo rattle tree --workspace     # one tree for each member, as `cargo tree --workspace`
$ cargo rattle tree -p server       # a member, by its `name` (a program has none: use its path)
$ cargo rattle test --workspace --exclude web
$ cargo rattle build               # at the root: every member (or the `default-members`)
$ cargo rattle run -p web          # one member's program, from anywhere in the workspace
```

- **Members.** `members` lists paths and globs (`*`, `?`, `[...]`, and `**` for any depth)
  from the root, with slashes. A glob takes the folders that have a `Rattle.json` and
  skips the others and the hidden ones; a path without a glob has to be such a folder.
  `exclude` removes folders again. `default-members` are the ones that a command takes at
  the root when you name none (all members otherwise). In a member's folder a command takes
  that member alone, as in Cargo.
- **Refused.** A member that is outside the root (`..`, an absolute path, a link that
  leaves it), the root itself as a member, an explicit path that is listed twice (a glob and
  a path that name one folder are one member), a member that has a `workspace` of its own,
  two members with one `name`, a folder below the root that is neither a member nor
  excluded, and any unknown key of `workspace`.
- **The root holds only `workspace`.** crates.bzl refuses every key of a `Rattle.json` that
  it does not know, and `workspace` is not one, so a root that was a program too could not be
  built. Put the program in a member folder. The root is read by this command alone.
- **One version of each package.** A program has one version of each package (the RFC,
  "Versions"), and so does a workspace: if two members list `http` with another version,
  url or sha256, every command refuses and names both. A `path` is compared from the root,
  so `../../libs/core` and `../../libs/../libs/core` are one. A member may list another
  member by `path`, as any path package.
- **The lock.** It is the lock of a program, with `members`: for each, its `path` and what
  its own `requires` asks for (the top-level `requires` is empty). `lock --locked` names a
  member that was added, removed or changed, and each member's requirements are checked
  against the one list of packages. A program that is not in a workspace gets the lock that
  it always had.
- **Commands.** `lock`, `vendor` and `update` take the whole workspace, as `cargo generate-lockfile`
  and `cargo vendor` do. `vendor` makes one vendor folder and prints, for each member, the
  `packages` to put in its `Rattle.json` (`path`s from that member's folder). `update` writes
  every member's `Rattle.json` that lists a package that moves, and adds a package that a
  moved one now needs to the members whose `packages` reach it. `tree`, `test`, `build`, `run` and
  `check` take `--workspace`, `-p NAME` and `--exclude NAME`. `test` runs the targets below each selected
  member's folder (a member has to be inside the Bazel module). `metadata` prints all members
  under `workspace` (`root`, `members` with their `path`, `name`, `package` and direct
  `dependencies`, `default_members`); its `root` is the member that you are in, and at the
  root of the workspace it has no package. All of these fields are new, so `format_version`
  stays 1.
- **Building.** All members build into one `target`, beside the root's `Rattle.json` (put it in a
  `.gitignore` there), so `clean` in any member removes what was built for all of them. In a member,
  `build`, `run` and `check` take that member; at the root they take the `default-members`, or all.
  Every selected member is read before the first is built. `--bin`, `--example`, `--examples` and
  `--lib` go to the members that have such a target. `run` needs one program: with several it names
  them, and `-p` or `--bin` chooses. A member that is only a list of packages has no `crates`, so
  Bazel builds it: it is skipped with a line that says so, and refused when you name it. Two members
  whose programs or libraries have one name would replace each other in `target`, so building both
  at once is refused, and `-p` builds one. Their files in `tests/` may have the same name.

Where it differs from Cargo, and why:

| Cargo | `cargo rattle` |
|---|---|
| the root may be a package too (`[package]` with `[workspace]`) | the root holds only `workspace`: crates.bzl would refuse the key in a program that Bazel reads |
| several versions of a package in one lock | one: a program has one version of each package, and the workspace shares its lock |
| `[workspace.dependencies]`, `[workspace.package]`, `workspace = true` | not here: no RFC has them, and crates.bzl would refuse each |
| `package.workspace` points a member at its root | not here: the root is found by walking up from the folder |
| `cargo update --workspace` | nothing to do: path packages and members never move |
| `cargo metadata` has `workspace_members` and `resolve` | `workspace.members`, with `packages` as for a program |
| `cargo test -p NAME NAME_FILTER` filters single tests | `-p` picks the Bazel targets below a member's folder; the filter is a text in the label, as for `test` |
| `-p` takes a package spec with a version | `-p` takes a `name`, or a member's path (a program has no name) |

## Design notes

- **Package names are crate names.** `crates.bzl` accepts lowercase letters
  and digits starting with a letter; dashes (the `rattle-*` repo convention)
  are refused, so a package is named by its crate, not by its repo. `pack`
  says so when it refuses.
- **`pack` checks the name and the version before it writes.** Both become the archive's file
  name, so a name that is not lowercase letters and digits, or a version with a slash, a space
  or a control character, is refused with a message. Whether the version is three numbers is
  the index's rule, and `publish` says so (`vers-form`).
- **`pack` synthesises a manifest** from `rattle.toml` + `BUILD.bazel` when no
  `Rattle.json` is present, so an existing repo can be packed today without
  first adopting the new format.
- **Build wiring is excluded from packages.** `crates.bzl` regenerates the
  build file from the manifest, so a package carries none: `pack` skips
  `BUILD.bazel`, `.bzl` files, and workspace metadata (plus `.git`).
- **`add` writes what Bazel re-checks.** The dependency entry holds the
  archive's sha256; Bazel checks the hash at build time, so nothing in the
  manifest has to be believed.
  Before it writes, `add` applies the rules to the archive that `publish` and
  `vendor` apply (one top folder `NAME-VERSION`, names that no system reads
  differently, no link, a manifest of the right form), so it never writes an
  entry that `vendor` would refuse. A download has a time limit and a size
  limit, and a download that fails says why and writes nothing.
- **32 MiB cap** mirrors `crates.bzl`'s `MOST_BYTES`: a package is source
  code, not a binary distribution.
- **`pack` is reproducible.** Every entry has a fixed time and mode, the system that
  made it is always Unix, the entries are in the order of their names, and the files
  are stored, not deflated (a zlib build changes deflate's bytes). So the same files
  give the same sha256 whatever their times, whatever the system's order of a folder
  and whatever machine or Python packs: anyone can pack a commit and compare the hash
  with the index's, and `publish --submit` can check an upload against a second
  packing. The 32 MiB cap is on the archive as stored.
- **The rules are copied, not imported.** `stack/` programs do not read `.github/`,
  so the index rules in `cargo-rattle` are a copy of the validator's, and the tests
  hold both to the validator's own vectors (`tests/fixtures/index_build.json`) and,
  when the validator is in the tree, to its verdict on every entry that `publish` and
  `yank` print.

## Running tests

```console
$ cargo rattle test [FILTER] [--target LABEL] [--test NAME] [--no-run] [-- BAZEL-ARGS]
```

It runs the `rattle_test` targets of the Bazel module, then the programs in the package's `tests/`, then
the doc tests, and stops at the first of the three that fails.

**`tests/` needs no Bazel.** Each `tests/NAME.rt` is a program that uses the package's libraries from
outside. It is built as `build` does it (nothing is proved), started in the package's folder, and passes
when it ends with status 0; a failed `assert!` panics, which is a failure. All of them run, also after one
fails, and one that runs for 10 minutes is stopped and fails.

```rust
// tests/api.rt
fn main() {
    assert!(tiny::twice(21) == 42);
}
```

`--test NAME` runs only that program, and FILTER keeps those whose name contains it. This differs from
Cargo, whose `tests/` files hold `#[test]` functions: only Bazel's harness runs those, so a file there that
has one is refused, wherever in the file or in its modules it stands, since nothing would run it. (One that a
`cfg_attr` gives is not seen.) A warning names a file that the tool cannot read as Rattle. A `tests/` with a `BUILD.bazel` of its own belongs to Bazel
and is not read. `test` does not build the examples, as Cargo's does. In a workspace the selected members'
tests run.

Rattle has one way to run `#[test]` functions: the Bazel rule `rattle_test`
(`rattle/bazel/rules.bzl`), which runs each `#[test]` in a process of its own. `test`
finds the `rattle_test` targets of the Bazel module that you are in (it looks for a
`MODULE.bazel` upward from the current folder, and lists the targets with `bazel query`,
leaving out those tagged `manual`) and runs `bazel test` on them. It proves and runs
nothing itself. Install Bazelisk as `bazel`, or name the program in `$BAZEL`.

It behaves like `cargo test` where Rattle lets it:

- **FILTER** keeps the test targets whose label contains it. This is not Cargo's rule:
  Cargo filters single tests by name, and Rattle's harness has no way to run one test
  alone, so the smallest unit is a target. `--target LABEL` names a target directly.
- **`--no-run`** runs `bazel build` on the targets, so they are compiled (and proved,
  for a proved crate), and no test runs.
- **The summary line** is `test result: ok. N passed; M failed; K ignored; T test
  targets`, summed from the targets' `test.log` files. Bazel's own output comes first.
- **The exit status** is 0 when every test passed and 101, as for `cargo test`, when a
  test failed or Bazel could not finish. A refusal (no module, no target) is 1, as for
  the other commands.
- **After `--`** the arguments go to Bazel: `cargo rattle test -- --define checked=off`.

Checked once for real, on 2026-12-21: with Bazel 9.3.1 and a compiler built from commit
441618f2, `cargo rattle test stack_test` in `rattle/` ran `//tests/runner/stack:stack_test` and
`//compiler/base/stack/tests:stack_tests_run`, and printed `test result: ok. 6 passed`.

### Doc tests

```console
$ cargo rattle test --doc [FILTER] [--no-run] [--compiler DIR] [-j N]
$ cargo rattle test --no-doc
```

As `cargo test` does with rustdoc, `test` also runs the code examples in the doc comments
(`///` and `//!`, and `/** */` and `/*! */` that start their line) of the libraries of the package that you are in, after the test targets
pass (`--no-run` and `--target` skip them). The package is the nearest folder at or above you with a
`Rattle.json`; its libraries are the `crates` that have a `src/lib.rt` (or `lib.rs`).
`--doc` runs only the examples and needs no Bazel. With `--no-run` it builds them and runs none: the
summary is then `build result: ok. N built and not run; ...`, and the exit status is 101 if one does not compile.

Each example is built as a program of its own that depends on the library (and on the
library's other crates of the package), with `rattle build --unproved`, and run. The compiler
is [the one that `build` takes](#start-a-program). Examples and no compiler is a refusal (exit 1), not a pass. **Nothing is
proved here**: an example checks what the library does, and the proofs stay with `rattle_test`
and Bazel.

Rustdoc's rules, as far as Rattle has them:

- **Which fences.** A fence of three or more backticks or tildes, bare or with `rust` or
  `rattle` and the words below. Any other word (`text`, `console`, `antt`) makes it not an
  example. Indented code blocks are not examples.
- **`ignore`** (and `ignore-WORD`) is listed as ignored and never built. **`no_run`** builds the
  example and does not run it. **`compile_fail`** passes if the build fails. **`should_panic`**
  passes if the program panics (it is aborted by an illegal instruction: status 132, or the
  signal 4; on an arm64 Mac 133, or the signal 5). `test_harness` is listed as ignored. The `editionYYYY` words are accepted and mean
  nothing.
- **Hidden lines.** A line that starts with `# ` (or is only `#`) is compiled and, in a
  rendering, hidden; `##` is a visible `#`. `#[attr]` and `#![attr]` lines are not hidden.
- **`fn main`.** An example with no `fn main` is put into one, with its `#![...]` and
  `extern crate` lines above it. The example names the library by its crate name
  (`use tiny::add;`), and its dependencies in the manifest are in reach as well.
- **`?`.** An example that ends with `(())`, as in `Ok::<(), String>(())` (often a hidden line),
  may use `?`. It is then the body of a function that returns that `Result`, and an `Err` is a panic.
- **Names.** `test src/lib.rt - inner::twice (line 14) ... ok`: the file from the package,
  the item's path (empty for the docs of the crate root), and the line of the opening fence.
  FILTER keeps the tests whose name has that text. The summary is
  `test result: ok. N passed; M failed; K ignored; F filtered out`, and a failure prints the
  compiler's or the program's output; the exit status is 101 if one failed.
- **Which files.** The root and the files that it reaches through `mod name;`
  (`name.rt`, `name/mod.rt`, `.rs` too), not a module with a `#[path]`.

Not supported: doc comments from macros or `#[doc = "..."]`, a `/** */` after code on its line, and
an example that needs a crate from another package (it is refused). The scan reads lines, not Rattle: a `///` line
inside a raw string, or braces in a raw string, can confuse the name of a test, never what runs.
The examples are not run by Bazel, so they do not show in `bazel test //...`.

The `stack/` crates are not in a Bazel module of their own: `stack/test.sh` (rustc) and
`stack/rattle.sh` (the Rattle compiler, unproved) run those.

## Benchmarks

```console
$ cargo rattle bench [FILTER] [--bench NAME] [--no-run] [--sample-size N] [--warm-up-time SECONDS] [--compiler DIR]
```

As `cargo bench` does, `bench` builds the programs in the `benches/` folder of the package that
you are in (`benches/NAME.rt`, or `benches/NAME/main.rt`; `.rs` too) and reports how long each
takes. A benchmark is a whole program with a `fn main`, and it names the package's libraries by
their crate names (`tiny::add`), as the doc tests do. It is built with the same command as a doc
test, `rattle build --unproved`, against every library crate of the package; the compiler is
[the one that `build` takes](#start-a-program). Benchmarks and no
compiler is a refusal (exit 1), also with `--no-run`. The compiler has one build mode and no
optimization switch, so there is no `--release` to choose. Nothing is proved here.

```console
$ cargo rattle bench
     Running benches/sum.rt
Benchmarking sum: Warming up for 1.0000 s
Benchmarking sum: Collecting 20 samples (one run of the program each)
sum                     time:   [12.318 ms 12.502 ms 12.711 ms]
                        noise:  3.18% (this run and the last: 3.18%; at least 2%)
                        change: [-1.2213% +0.4120% +2.1402%] (p = 0.71 > 0.05)
                        No change in performance detected.
Found 1 outlier among 20 measurements (5.00%)
  1 (5.00%) high mild
```

**What is measured, and what is not.** One *sample* is one run of the whole program, timed with
`time.perf_counter` of this command from the start of the process to its end. That includes the
loading of the program and its start-up; the time in `fn main` is not separated out. So `bench` fits programs that run for milliseconds or longer; it cannot tell you the cost of
one call of a function, as criterion does by repeating a closure, and a benchmark that wants that
loops inside `main` itself. A clock inside the program is not used: `std::time::Instant` reads
`clock_gettime`, which the standard library has for Linux only, and a program that timed itself
would have to be written for it. The program's standard output is dropped; its standard error is
shown if it fails. It runs with the package folder as its working directory, as Cargo runs a
bench target, and with no input.

The numbers follow criterion's user guide ("Command-Line Output", "Analysis Process"), with the
differences named here:

- **Warm-up.** The program is run again and again for `--warm-up-time` seconds (default 1; at
  least one run), and these runs are not counted. Criterion warms up a loop for 3 seconds.
- **`time: [low mean high]`.** The mean of `--sample-size` runs (default 20, at least 10, as
  criterion's rule), with a 95% confidence interval from 2000 bootstrap resamples (criterion
  takes 100,000, and fits a line through its samples for the middle number). The random draws
  use a fixed seed, so the same samples print the same numbers.
- **Outliers.** Tukey's fences, 1.5 and 3 times the interquartile range, counted as `low
  mild`, `low severe`, `high mild`, `high severe`. They are reported and kept in the data.
- **Change.** Each run saves its samples in `target/rattle-bench/NAME.json` (a list of nanosecond
  times, format 1) of the package, and the next run compares with them: the relative change of the
  mean with its 95% bootstrap interval, and a p-value from a bootstrapped t-test on the two
  sets. `p < 0.05` and both ends of the interval beyond the noise is "Performance
  has improved." or "has regressed."; `p < 0.05` and less is "Change within noise threshold.";
  otherwise "No change in performance detected." Samples that are in the file and cannot be read
  are said so on standard error, and replaced. The saved file is from this machine: compare
  runs of one machine only. `--save-baseline` and `--baseline` are not there; the last run is
  the only baseline.
- **Noise.** Criterion takes a fixed 2% as noise. A machine that also does other work has more, and
  then the same program is said to have regressed. So `bench` measures the noise, prints it, and
  claims a change only beyond it. The number is the largest of three: 2%; how far apart the
  means of two runs can be by chance (95 times in 100), from the means of five parts of each run
  in time order, which shows a machine that gets slower or faster for a while; and what two runs of
  one program really differed by, the last five times. The saved file holds the SHA-256 of the
  program for that: if the program is byte for byte the one of the last run, the difference is
  reported as noise and never as a change. To learn the noise of your machine, run
  `cargo rattle bench` two or three times before you change the code. What the number cannot show:
  that the machine was different for the whole of a run (another power mode, another load) and had
  not been so before.
- **Selecting.** FILTER keeps the benchmarks whose name has that text; `--bench NAME` (repeatable,
  `*` and `?` match) names targets, and a name that matches none is refused. `--no-run` builds and
  prints where each program is (`target/rattle-bench/NAME.bin`). The benchmarks run one after the
  other, because they share the machine. The first one that fails (it did not build, ended with a
  status other than 0, panicked, or ran for more than 10 minutes) stops the run with exit 101,
  as `cargo bench` stops at the first executable that fails.

The programs and samples are written into `target/` of the package, and `pack` leaves that
folder out of an archive, as `cargo package` does.

Not there: `--save-baseline`, `--baseline`, throughput, plots, benchmarks that need a crate of
another package (refused, as for the doc tests), `#[bench]` functions inside a library, and
benchmarks of a package that is not a folder with a `Rattle.json`.

## Coverage

```console
$ cargo rattle coverage [--bin NAME] [--counts] [--lcov FILE] [build options] [-- ARGS]
File            Lines  Missed      Run  Missed lines
src/main.rt        10       3    70.0%  16, 20-23
src/shapes.rt       3       2    33.3%  12-13
Total              13       5    61.5%
$ cargo rattle coverage --test [--bin NAME] [--counts] [--lcov FILE] [build options] [-- WORDS]
```

This builds a program, runs it with ARGS, and prints which lines ran. The exit status is the program's
own. With `--test` it runs the package's tests in place of a program: see below. `--counts` also prints
the source with how often each line ran, and `--lcov FILE` writes the lines and their counts in lcov's format, which
`genhtml` and most editors read. In a workspace it takes one member's
program, picked as `run` picks it, or with `--test` the tests of one member (`-p NAME`); the other members
count as other packages. An example or a program of `tests/` cannot be chosen.

The compiler has no coverage counters. The tool copies the package's own crates into
`target/coverage/marked`, puts a call before each statement and match arm of the copy, on the same line,
and builds that. Your source is not touched. The copy is built without proofs, and nothing about it is proved. Each
mark is written to a file when it first runs, so a panic or `std::process::exit` does not lose that a line ran.

**How often a line ran.** The number is that of its statement that ran most: for `for x in list { f(x) }` on one
line, how often `f` was called. It is 0 if one of its statements did not run. The runs of all threads, and with
`--test` of all tests, are added up. The numbers are exact when `main` returns. A process that ends in
another way (`std::process::exit`, a panic, a signal) leaves out what it had not written yet: a count up to 32 is
still exact, and a higher one can be up to a 16th too low. A note says so.

**What a line is.** A line counts if a statement starts on it, the value at the end of a block, or the
value of a match arm or a closure without braces. It ran if all of those on it were reached, so
`list.map(|x| x + 1)` on one line shows as missed when the closure is never called. A statement over
several lines counts once, at its first line.

**Tests.** `--test` runs the `#[test]` functions in the package's crates, or only in the program that
`--bin` names, and then prints the same report. WORDS choose the tests that have one of them in their
name. As under Bazel, each test runs in a process of its own for at most 60 seconds, `should_panic` and
`#[ignore]` count, and a test that ends the program early fails. What a test prints is shown when it
fails. If one fails, the report still comes and the exit status is 101. The tests run in the package's
folder. Limits:

- the tests in the folder `tests/` and the examples in doc comments do not run.
- a test in a crate that calls foreign code (C, libc included) does not build.
- it is not available for Windows yet.
- `should_panic` needs a compiler whose panics end a program with `SIGILL`, as on x86-64. With one that
  raises `SIGTRAP` on ARM64, such a test counts as failed.
- `should_panic(expected = "...")` finds the message of a `panic!` or `assert!` only in an unconfined crate,
  since no other crate prints it.

**What is not counted:**

- `const fn` (their number is printed), `asm fn`, and what stands inside a macro call.
- code under `#[test]` and `#[cfg(test)]`, which a program leaves out. Other `cfg` conditions are not
  evaluated: a function that one leaves out shows as missed, and a statement that one leaves out shows
  as run when the program gets there.
- files that no `mod` of the crate reaches, and other packages.
- a file that the tool cannot read as Rattle: it is built without marks, and a warning names it.

A marked program is slower and larger, and a panic message names the copy's path and a later column. An
`include_str!` or a `#[path]` of a file outside `src/` (for `src/bin/NAME.rt`, outside `src/bin/`) does not
find it from the copy. There is no report for doc tests, benchmarks or fuzz targets yet; `fuzz run` uses the marks to choose inputs.

## Installing a program

```console
$ cargo rattle install --path DIR [--bin NAME] [--root DIR] [--force] [-- BAZEL-ARGS]
$ cargo rattle install --list [--root DIR]
$ cargo rattle uninstall NAME... [--root DIR]
```

A Rattle program is a `rattle_binary` target (`rattle/bazel/rules.bzl`) of a Bazel module.
`install --path DIR` lists the module's programs with `bazel query`, runs `bazel build` on
one, and copies the executable that Bazel made into `ROOT/bin/NAME`. It builds nothing else
and adds no way to skip a proof: a proved program is proved by that build. Install Bazelisk
as `bazel`, or name the program in `$BAZEL`.

- **Which program.** Without `--bin`, a module with exactly one program installs it; with
  several, the command stops and lists them. `--bin NAME` picks one by target name, and
  `--bin //package:name` names a label that is taken as it is (also a target tagged
  `manual`). The harnesses that `rattle_test` makes (`NAME_harness`, `NAME_io_harness`) are
  not programs. The file is named after the target.
- **Where.** `ROOT` is `--root`, else `$CARGO_INSTALL_ROOT`, else `$CARGO_HOME`, else
  `~/.cargo`; the program goes into `ROOT/bin`, which is made if it is missing. A warning
  says so when that folder is not on `PATH`.
- **What is written.** The file is copied to a name of its own in `bin/` and moved into
  place, so a failed copy leaves the old program. `ROOT/.rattle-install.json` records, for
  each program, its package and version (from the module's `Rattle.json`, if it has one),
  the folder and the label. A record that is not in this format is refused and never
  overwritten.
- **`--force` (`-f`).** Without it, `install` refuses (before it builds) a program that the
  record has, and a file in `bin/` that it did not write. With it the file and its record
  are replaced; a folder in the way is never replaced.
- **`--list`** prints `NAME vVERSION (FOLDER)` for each recorded program and builds nothing.
- **`uninstall NAME...`** removes those files and records. It removes only what the record
  names, so `uninstall ../x` or a file that Cargo put there is refused, and a refusal
  removes nothing.
- **After `--`** the arguments go to `bazel build`, and to `bazel info bazel-bin`, which says
  where the output is: `cargo rattle install --path . -- -c opt`.

**What is not here.** `cargo rattle install NAME[@VERSION]` is
accepted and refused: a package archive holds crates and no build file, and no RFC says
which program a package builds or where its build file comes from, so there is nothing to
build from an archive. The RFC has to answer that first (the manifest would need a field for
the program, and `crates.bzl` and the index validator would learn it). `--git`,
`--registry` and installing without `--path` are not there either.

Differences from `cargo install`, each deliberate:

| `cargo install` | `cargo rattle install` |
|---|---|
| `NAME` is a crate on crates.io | `NAME` is refused for now; only `--path DIR` works |
| `--path` is a package folder | `--path` is a Bazel module folder (it has `MODULE.bazel`) |
| builds with `cargo build --release` | builds with `bazel build`; flags go after `--` |
| records in `.crates.toml` and `.crates2.json` | records in `.rattle-install.json`; Cargo's two files are never touched, so the two tools do not read each other's installs |
| `--version`, `--bin`, `--bins`, `--example`, `--features`, `--locked`, `--target`, `--debug`, `--no-track`, `-j`, `--git`, `--index`, `--registry` | only `--bin`, `--root`, `--force` and `--list`; `--version` is accepted for a name and refused |
| `--root` also reads `install.root` of Cargo's config | `--root`, `$CARGO_INSTALL_ROOT`, `$CARGO_HOME`, `~/.cargo` |
| `cargo uninstall NAME` takes a package, with `--bin` | `uninstall` takes the names of programs |
| `cargo install --list` shows packages and their programs | `--list` shows programs |
| reinstalling the same version is ignored | it is refused unless `--force`, whatever the version |
| a program is `NAME.exe` on Windows | Rattle programs are Linux executables; the file is named after the target |

## Toolchains

`cargo rattle toolchain` keeps several compilers and chooses one, as rustup does. A toolchain is
a compiler package: a folder with `rattle` and `std/`, the one that `--compiler` names. **No
compiler is published yet**, so you link one that you built, or install an archive that someone
gives you with its sha256.

```console
$ cargo rattle toolchain link dev /work/compiler                  # a folder; it stays where it is
$ cargo rattle toolchain install a1 a1.tar.gz --sha256 988fe8...  # a file or an https:// URL
$ cargo rattle toolchain list
a1 (default)
dev -> /work/compiler
$ cargo rattle +dev bench                                         # for one command
$ cargo rattle toolchain default dev
$ cargo rattle toolchain show
dev (default)
```

A folder pins its compiler with a `rattle-toolchain.toml`, in it or above it:

```toml
[toolchain]
channel = "a1"
url = "https://example.org/a1.tar.gz"   # optional; needs sha256
sha256 = "988fe8..."                    # optional
```

- **The order.** `--compiler`, then `+NAME`, then `$RATTLE_COMPILER`, then the nearest
  `rattle-toolchain.toml`, then the default. `show` says which one it was, and `which` prints
  the path of its `rattle`. A pinned toolchain that is missing is an error, never the default.
- **What uses it.** The commands that run a compiler: `build`, `run`, `check`, `test --doc`,
  `bench`, `coverage` and `fuzz`. With nothing chosen, they
  look on `PATH` and in the folders of a downloaded package. A Bazel build does not use it: it uses the
  compiler that its module names.
- **`install` with no name** installs what the file pins. It is the only command that downloads,
  so entering a folder with a pin fetches nothing. With a `sha256` in the file, a toolchain of
  that name from another archive, or a linked one, is refused.
- **What is checked.** The sha256 first. Then the archive (`.tar.gz`, `.tar.xz` or `.tar.bz2`,
  with or without one top folder) may hold only files and folders, at paths inside it, each once.
  The toolchain appears whole or not at all, and `--force` keeps the old one if the new one is
  refused. The `._NAME` entries that the `tar` of macOS adds are left out.
- **The sha256 says that you have the archive that was meant, not that it is good.** A compiler
  runs with your rights: install one only from people you trust.
- **Where.** `~/.rattle/toolchains/NAME`, and the default in `~/.rattle/settings.toml`.
- **Not there:** `stable` and other published versions, `update`, targets, components,
  `override set` (use the file) and `run` (use `which`). `link` makes a symbolic link, which
  Windows allows only in developer mode or to an administrator.

## Fuzzing

```console
$ cargo rattle fuzz list
$ cargo rattle fuzz run TARGET [PATH...] [--runs N] [--max-total-time SECONDS] [--max-len N] [--seed N] [--timeout SECONDS] [--no-coverage] [--compiler DIR]
$ cargo rattle fuzz tmin TARGET FILE [--runs N] [--timeout SECONDS] [--compiler DIR]
```

As `cargo fuzz` does ([the book](https://rust-fuzz.github.io/book/cargo-fuzz.html)), a fuzz target is
`fuzz/fuzz_targets/NAME.rt` (`.rs` too) in the package that you are in. It is a whole program with a
`fn main` that reads one input from the file named by its first argument, and that panics, or
otherwise crashes, when the input shows a bug. It names the package's libraries by their crate names,
and it is built once, with the command of the doc tests (`rattle build --unproved`, against every
library crate of the package; the compiler is [the one that `build` takes](#start-a-program)). No compiler is a refusal (exit 1). `list` needs none.

```rust
// fuzz/fuzz_targets/parse.rt
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let data = std::fs::read(path).unwrap();
    tiny::parse(&data); // may panic
}
```

`run` reads the inputs in `fuzz/corpus/NAME` (or starts from one empty input), runs each once, and
then runs inputs that it makes from them: it flips a bit, changes, inserts or deletes bytes, copies a
piece of the input to another place in it, splices the start of one input and the end of another,
or writes an interesting number (0, 1, 255, 65535, 2^31 - 1, ... as 1, 2, 4 or 8 bytes, in either
byte order). An input that runs a statement that no input ran before joins `fuzz/corpus/NAME`, and is
changed further in its turn. Each run is one process, with the input in a file and no standard input. It goes on until
`--runs` runs or `--max-total-time` seconds are over, or for ever, as `cargo fuzz` does, until a crash.
A PATH that is a file is run alone, as `cargo fuzz run TARGET FILE` does, to replay a crash; a PATH
that is a folder adds seed inputs.

A **crash** is a panic (a Rattle panic aborts with an illegal instruction: status 132, or -4 as a
signal), any other signal (a stack overflow should be one: not tried), a Windows exception code (0xC0000000 and above),
or a run over `--timeout` seconds (default 10: a hang). The input is written to
`fuzz/artifacts/NAME/crash-SHA1` (`timeout-SHA1` for a hang), the program's last standard error is
shown, and the command prints how to replay and shrink it. The exit status is 101, as for the other
commands of this tool that fail a run. (`cargo fuzz` fails with status 1; the program
under test can also be run by hand: `target/rattle-fuzz/NAME/target.bin FILE`, once a replay has built it.) A program that
ends with some other status, such as 1 to refuse an input, did not crash.

`tmin` runs the crashing file once to see how it crashes (a panic, a hang, or a given signal), then
tries cutting out pieces of it, from halves down to single bytes, and then setting bytes to 0, and
keeps each change that crashes in the same way. It stops after `--runs` attempts (default 255, as
`cargo fuzz tmin`) and writes `fuzz/artifacts/NAME/minimized-from-SHA1` (SHA-1 of the original).
It refuses an input that does not crash.

**What is different from `cargo fuzz`:**

- **Coverage by statements.** The compiler has no coverage counters, so `run` builds the target
  and the package's own crates from a copy in `target/rattle-fuzz/NAME/marked`, with the marks of
  [`cargo rattle coverage`](#coverage) before each statement and match arm. An input is kept when it
  runs a new one, or ends the program with a new status, and not after 2000 inputs. `cov` in the
  output is the number of marks that ran so far. That is a weaker guide than libFuzzer's: it does
  not see how often a statement ran, both sides of `a && b`, or code of the standard library, and
  it does not learn from comparisons. So a bug behind five conditions on one byte each is found, and
  one behind a comparison of four bytes at once (a magic number, a checksum) is not: give a seed input
  that has it. The marks do not move a line, but the columns in a panic message are the copy's.
  A replay and `tmin` use the program without marks.
- **Without marks** (`--no-coverage`, or a copy that does not build, which is said on standard
  error) an input is kept when how the program ended (its status) together with the hash of its
  standard output is new. Then a target can help by printing a short summary of what it did.
- **One process for each input** (the cost of starting a process), where libFuzzer runs
  the target in a loop in one process. It is slow, and a crash is cleanly isolated.
- **`--seed N` makes a run repeatable** (the same inputs in the same order, for a target that gives
  the same answers). Without it, the seed comes from the clock and is printed.
- Options use `cargo fuzz`'s spelling where one exists, without libFuzzer's `-max_len=N` form after
  `--`: `--runs`, `--max-total-time`, `--max-len` (default 4096), `--seed`, `--timeout`.
- Not there: `init`, `add` (write `fuzz/fuzz_targets/NAME.rt` yourself), `cmin`, `coverage`, `fmt`, `--jobs`, sanitizers,
  dictionaries, `-fork`, and structured inputs (`Arbitrary`): the input is bytes.
- Nothing is proved. The target is built with `--unproved` and runs as an ordinary program with the
  rights of the user. `pack` leaves out `target/` but not `fuzz/`: delete `fuzz/artifacts` and
  `fuzz/corpus` before you pack if you do not want them in the archive.

## Tests

`tests/test_cargo_rattle.py` covers the paths that can fail quietly: packing a
manifest-authored and a synthesised package, the 32 MiB refusal, the name
rules, malformed archives, a missing manifest, a checksum mismatch, and
`proof-status` rendering. Run them with:

```console
$ python3 -m unittest discover -s tests -v
```

`tests/test_test_command.py` covers `test`: the targets it picks, the filter, `--no-run`,
the summary line and the exit statuses, against a fake `run_bazel` that records its
calls (no test starts Bazel or the compiler).
`tests/test_build.py` covers `new`, `init`, `build`, `run`, `check` and `clean`: the three files of a new package,
the names it refuses, the finding of the compiler, the command line of each step (Linux's and Windows's), the
order of crates, what makes a build fresh, a failed build and Ctrl+C, paths with spaces, commas and non-ASCII
letters, packages by path and by archive, and the status lines. The compiler is a stand-in (`run_compiler`),
so no test needs the real one; with `RATTLE_COMPILER` set to a Linux compiler package it also builds and runs
real programs.
`tests/test_package_targets.py` covers `src/bin/`, `examples/` and `tests/`: what is found, each refusal, the
right program for each name, and passing, failing and unbuildable tests, with and without a Bazel module; with
`RATTLE_COMPILER` set it also builds and runs a real package.
`tests/test_doc_tests.py` covers the doc tests: the fences, hidden lines, the wrapper, the names (also in
nested modules), `?`, each attribute and the refusals, against a stand-in compiler (a shell script); with
`RATTLE_COMPILER` set to a compiler package it also builds and runs real examples.
`tests/real_compiler.py COMPILER OUT` makes such a package from a `rattle` and this checkout's library, and runs the
tests that need one: none may be skipped. `.github/workflows/rattle-programs.yml`
does that each week, with the compiler of that week's commit.

`tests/test_bench.py` covers `bench`: finding the targets, the statistics (interval, outliers, change,
the words of the verdict), the saved samples, and the running against a stand-in compiler; with
`RATTLE_COMPILER` set it also builds and times a real program.

`tests/test_one_compiler.py` covers that `build`, `check`, `test --doc`, `bench` and `fuzz` take one and the same
compiler, wherever it is found, and the refusals when there is none.

`tests/test_install.py` covers `install`, `install --list` and `uninstall`: the choice of the
program, the refusals that come before a build, `--force`, the record and its refusals, the
root, and that a failed build or a missing output changes nothing. A fake `run_bazel` answers
and blocks nothing else; the network is blocked.

`tests/test_toolchain.py` covers `toolchain`: the archives that are refused and that nothing is left of them, `--force`,
the order of the choice, the pin and its sha256, and links. Its compilers are stand-ins, and its downloads a fake.

`tests/test_coverage.py` covers `coverage`: where the marks go, the report, and the command with the
stand-in compiler, for a program and for tests. With `RATTLE_COMPILER` set to a compiler package that builds for
this machine, it also builds and runs marked programs, checks how often their lines ran, and runs the marked tests of three crates.

`tests/test_fuzz.py` covers `fuzz`: each mutator, the shrinking and the loop as pure functions with fixed seeds, the
running against a stand-in compiler (a crash, a signal, a hang, `--seed`, the corpus, `tmin`, the marked
copy, each refusal); with `RATTLE_COMPILER` set it also finds and shrinks a real panic, and finds one that only
coverage leads to.
`tests/test_workspace.py` covers workspaces: the finding of members (paths, globs, `exclude`,
`default-members`), each refusal, the lock at the root and `--locked` for it, `-p`,
`--workspace` and `--exclude` for `tree` and `test`, `metadata`, `vendor` and `update`.
`tests/test_workspace_build.py` covers `build`, `run`, `check`, `test` and `clean` in one: which members are
taken, the shared `target`, and the outputs that two members may not both write.

`tests/test_update.py` covers `update`: the bounds, yanked versions, what a version
requires, `--precise`, `--recursive` and `--dry-run`, and that a refusal writes nothing. The index
is a folder that each test fills.

`tests/test_config.py` covers `.rattle/config.toml`: which file wins, registries, aliases, and
that `--submit` is refused for another registry.
`tests/test_remove.py` covers `remove`: both tables, the refusals (each leaves the file as it was), what is
needed by a package that stays, the three sources of that, `--dry-run`, and workspace members.

`tests/test_index_round_trip.py` takes a package the whole way through an index that is a folder: `new --lib`,
`publish`, the validator's checks of that change (`.github/scripts/crate_index.py`), `search`, `add NAME`, and a
build with `--offline --archives`; with `RATTLE_COMPILER` set the program also runs.

`tests/test_search.py` covers `search`: what matches and in which order, the display, the
cleaning of text, and both sources (a folder, and a `search.json` that a fake serves).

`tests/test_publish.py` covers `publish`, `yank` and `unyank`: each rule of the
index that an entry can break has a package that breaks it and is refused with the
validator's code (`license-form`, `name-reserved`, `url-host`, `requires-yanked`,
`zip-name-windows`, ...), a good package gives the exact line, and nothing reaches
`gh` or the network without `--submit` (both are replaced by fakes that record their
calls; no test opens a connection). `tests/test_metadata.py` covers `metadata`: each status, the format, the reading of
`requires`, and that no connection opens. `tests/test_lock.py` covers `lock`: what the file holds, a second run, each refused
requirement, `--offline`, every way that `--locked` can disagree, and `vendor --locked`. `tests/test_tree.py` covers `tree`: the drawing,
the `(*)` mark, a cycle, the leaf for a missing manifest, and both charsets. `tests/fixtures/` holds copies of the index's
first files (see `NOTE.txt` there).

## Status

v0.1.0. `add` takes a URL or a name from the index (`add NAME[@VERSION]`),
`update` moves entries to newer compatible versions, and `publish` and `yank`
make the index's entries.