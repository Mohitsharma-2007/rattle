# Installing a prebuilt compiler

*This page is Open Rattle's, not upstream's (#1371). It is kept beside the script, under `tools/`, where the owner reads a change before it merges: it holds the command that people paste into a shell, and the steps that make the release key.*

**No release has been published yet.** Everything below is ready for the first one, which is the owner's decision. Until then, build the compiler from source as [the README](../../rattle/README.md#building-from-source) says. `install.sh` installs nothing: its release key is empty until the owner makes the key, and after that there is nothing to download until the first release is published.

## One command

On x86-64 Linux with AVX2:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/openrattleorg/rattle/main/tools/install/install.sh | sh
```

For automation, check the download before starting the shell. A pipeline normally returns the status of its last command, and `sh` can succeed on empty input if `curl` failed. In a new directory, run:

```sh
curl --proto '=https' --tlsv1.2 -sSf -o install.sh https://raw.githubusercontent.com/openrattleorg/rattle/main/tools/install/install.sh &&
    sh install.sh
```

[`install.sh`](install.sh) picks the package for this machine, downloads `SHA256SUMS` and its signature from the latest release, checks the signature against the release key written in the script, checks the package's SHA-256 against `SHA256SUMS`, and unpacks it into `~/.rattle/rattle-x86_64-linux`. It then links `rattle` and `cargo-rattle` into `~/.local/bin`, and says so if that folder is not on `PATH`. If a check fails it stops before it changes anything. `--version v0.1.0` takes another release, `--home DIR` and `--bin-dir DIR` other folders, and `--help` lists the rest. After the one command, options follow `sh -s --`, as in `… | sh -s -- --version v0.1.0`.

It needs a POSIX shell, `curl`, `tar`, `gzip`, `find`, `readlink`, `sha256sum` (or `shasum`), and `ssh-keygen` from OpenSSH 8.1 or later, which checks the signature. To use the compiler you also need Python 3.11 or later for `cargo-rattle`. Rust, Bazel and a C compiler are not needed.

This is a real run, on x86-64 Linux, of a package made by `package.sh` and signed with a key made for the test, installed from a folder (`--base-url file://…`) because no release exists yet. The `install.sh` it ran is a copy with that test key on its `RELEASE_KEY` line: the script in this repository has no key yet and installs nothing.

```console
$ sh install.sh --base-url file:///tmp/rattle-demo/release
rattle install: downloading SHA256SUMS from file:///tmp/rattle-demo/release
rattle install: SHA256SUMS is signed by the release key
rattle install: downloading rattle-x86_64-linux.tar.gz
rattle install: rattle-x86_64-linux.tar.gz matches SHA256SUMS
rattle install: installed v0.0.0-e2e in /tmp/rattle-demo/home/.rattle/rattle-x86_64-linux
rattle install: rattle and cargo-rattle are on PATH, in /tmp/rattle-demo/home/.local/bin
rattle install: next: cargo-rattle new hello && cd hello && cargo-rattle run   (tools/install/README.md)
$ cargo-rattle new hello && cd hello && cargo-rattle run
     Created binary (application) `hello` package
   Compiling hello v0.1.0 (/tmp/rattle-demo/home/hello)
    Finished `dev` profile target(s) in 0.07s
note: nothing was proved, so the program comes with no guarantee.
     Running `target/debug/hello`
Hello, Rattle! Twice 21 is 42.
```

`cargo-rattle` is the same script as [`stack/cargo-rattle`](../../stack/cargo-rattle/README.md); with Cargo installed, `cargo rattle` works too. To call the compiler yourself, give it the package's `std/`:

```sh
std=~/.rattle/rattle-x86_64-linux/std
rattle build --unproved --crate-name hello --output hello \
    --library-crates core,os,access,heap,global,alloc,std \
    $(for c in core os access heap global alloc std; do echo $c=$std/$c.rti; done) \
    hello=main.rt,core,std
```

Keep your own files outside the package folder. The script writes `.rattle-install` there and replaces the whole folder on an upgrade. If a file or an unmarked folder already occupies that path, move it or choose another `--home`. Keep `--bin-dir` outside the package, even through links. The script can replace existing links for the two commands. It leaves ordinary files at those paths alone and asks for another location.

The script checks that both commands can run from the destination filesystem. It stages the links in the bin folder, saving any links it replaces until the new package is in place. If a rename fails or a signal interrupts the swap, the script tries to restore the old package and links. If the package cannot move back, it prints the path of the saved copy. Further attempts leave that copy alone until an install succeeds. A power loss or a process killed with SIGKILL can interrupt that recovery.

Run one install at a time in a given home or bin folder. There is no lock between the two renames that replace the package. Cleanup checks for a live process by its number, which only works on the same host and in the same PID namespace.

## Platforms

| Platform | Package |
|---|---|
| x86-64 Linux, with AVX2 | `rattle-x86_64-linux.tar.gz` |
| macOS on Apple silicon | none yet: the compiler does not run there until #290 (see #998 and #1290). `install.sh` says so and stops. Use a Linux VM meanwhile ([building on macOS](../../antt/docs/building-on-macos.md)). |
| Anything else | none. `install.sh` says so and stops. |

A port that ships a package adds one line to the platform table in `install.sh` and a build to `release.yml`.

## What the package holds

`rattle-x86_64-linux/` holds what [`stack/rattle.sh`](../../stack/rattle.sh) and `cargo-rattle` call a compiler package:

- `rattle`, the compiler that [`bootstrap.yml`](../../.github/workflows/bootstrap.yml) built at the tag's commit, with no seed;
- `std/`, the code of the standard library's seven crates (`core`, `os`, `access`, `heap`, `global`, `alloc`, `std`), built without proofs as [Building without proofs](../../rattle/README.md#building-without-proofs) does;
- `cargo-rattle`, as it is at the tag's commit;
- `VERSION` (the tag, the commit, the compiler's SHA-256 and the platform), `LICENSE`, `NOTICE`, and under `licenses/` every license and notice file of `rattle/` and `antt/`, at its path.

**It does not yet hold every notice of what is linked into the compiler.** `rattle` is linked statically: besides this repository's code it holds the Rust standard library, musl, LLVM's unwinder and the crates that AnTT depends on. [`rattle/bootstrap/notices.sh`](../../rattle/bootstrap/notices.sh) gathers the licenses and notices of all of that into `build/notices`, and says that the folder has to go wherever the compiler goes. No workflow runs that script, so the package has only what is in this repository: musl's and the unwinder's texts are under `licenses/rattle/bootstrap/`, and the Rust standard library's (`COPYRIGHT-library.html` and its license texts) and each outside crate's are missing. What a published release must hold is the owner's decision; until it is made this stays an open step of the checklist's row.

[`package.sh`](package.sh) makes it, and the same inputs give the same bytes, whatever the umask and whatever an earlier build left in `bazel-bin`. `install.yml` makes it twice, the second time under another umask, and compares the two sums. `package.sh` itself reads its tar back and stops unless the files above, a license under `licenses/` and the modes are there as they must be.

## What the checks show, and what they don't

- **The signature** shows that `SHA256SUMS` was signed with the release key. Only a run on a tag `v*` that the owner approved can read that key ([Making a release](#making-a-release)). The sum then ties the package to it. Both together show that the package is the one the release workflow made. They don't show that the compiler is correct.
- **The compiler is unverified.** It links AnTT and musl and was built without checking proofs ([the README](../../rattle/README.md#bootstrapping)), and nobody has rechecked its backend's proofs for a release with AnTT alone ([the recheck](../../rattle/bootstrap/recheck/README.md)).
- **`std/` is built without proofs**, so a program built with `--unproved`, as above, has no theorem. A proved build still goes through Bazel in a checkout ([Getting started](../../rattle/README.md#getting-started)), with this compiler at `rattle/build/rattle`.
- **An older release** is signed by the same key, so someone who controls the download can serve an older version in place of the latest. `--version` names the one you want, and the script then refuses a package whose `VERSION` names another release. `~/.rattle/rattle-x86_64-linux/VERSION` says which one you have.

## Making a release

[`release.yml`](../../.github/workflows/release.yml) is started by hand on a tag `v*` of a commit of `main` (`gh workflow run release.yml --ref v0.1.0`; in this repository only `main` starts runs on a push). The commit must have the release key in its `install.sh`: it is the one that merged the key's pull request (step 3 below), or a later one. The owner approves signing after four checks pass.

- **`package`** has no secret, and its token can only read. It stops at once if the tag's `install.sh` has no release key: `sign` would refuse that tag only after the owner's approval. It takes the compiler from the latest successful first attempt of a scheduled or manual source build at the tag's commit. The whole run, including the comparison of the two builds and the test programs, must have passed on its first attempt. The job checks the artifact ID and SHA-256 recorded by the build job and refuses a missing, replaced or expired upload. The workflow requests 90 days of retention for the compiler. If there is no qualifying run, start a new one on the tag with `gh workflow run bootstrap.yml --ref v0.1.0 -f from=source` and allow four to six hours. Before invoking the compiler, the job records its SHA-256. It uploads the package and `SHA256SUMS` and passes the upload ID to `trial` and `sign`.
- **`trial`** downloads that ID on a fresh runner and records the archive's SHA-256 before running anything from it. It signs a copy with a temporary key, installs it and builds and runs hello world. It has no release secret.
- **`macos`** calls [the macOS release build](../../.github/workflows/macos-build.yml) for AnTT on Apple silicon. This checks the proof tools. The compiler package is for Linux.
- **`outside`** calls [the outside-project checks](../../.github/workflows/outside-projects.yml). The new compiler comes from the same bootstrap run as the package and must have the same SHA-256. It is compared with a source build of an older commit that passed on its first attempt and still has its compiler. The newest one on `main` goes first, then those on other branches. A build of a tag `v*` doesn't count, since its release may have been held for the very fault that the comparison should find. One with the same bytes is passed over, and the summary names the one that was taken. The comparison downloads the older commit's upload by ID. It checks the ID and SHA-256 against the source job and verifies the zip before unpacking it. If the earlier workflow predates build records, the upload must be from the source job’s upload step and the zip must match the digest recorded by GitHub. The jobs that run the projects get no secrets. Any of these holds the release:
  - There is no such build. Start one with `from=source` on a branch at an older commit of `main` whose compiler has other sources. (A commit from before #1614 has no such input: leave it out there, and it builds from source.) When it has passed on its first attempt, re-run the failed jobs.
  - A project comes less far with the new compiler. If it may go on, add a line for this project's commit and this compiler to `looked_at` in [the project list](../../.github/outside-projects.json) on `main` and re-run the failed jobs. The list must still have the project. If the compiler has to be fixed, start a new release on a tag of the fixed commit: a re-run keeps the old compiler. If the project's log shows a failed download or lost memory, re-run that project's job within two days, while the run still has both compilers. Later, start the release again on the same tag.
  - No project ran with both compilers, or a project's job broke. Start the release again on the same tag. If a project's job is red, re-running the failed jobs within two days can be enough. A project that could not be fetched leaves its job green, so that re-run would not try it again.

  A project that fails at the same step with both compilers does not hold the release. Read the table before you approve.
- **`sign`** waits for the owner to approve the run. It downloads the same ID, checks the archive against the trial's digest, and checks both tools against their release inputs. It checks the names and modes of all 42 library files. Their contents come from the package build and are covered by the trial digest. The signing job does not rebuild them, and hello world exercises only part of the library. It stops if the tag moved or already has a draft or release. It signs `SHA256SUMS`, installs with the tag's own `install.sh` and uploads the three files to a **draft**. It never runs the installed programs.

Publishing the draft is the owner's decision. A published release also gets its entry in [`RELEASE_NOTES.yaml`](../../RELEASE_NOTES.yaml), which holds one for each release tag, by a pull request.

The one command installs the release that GitHub marks as the latest. A tag with a `-` in it, such as `v0.2.0-rc.1`, is drafted as a pre-release, and GitHub never gives a pre-release that mark. A release of an older line that is published after a newer one would take the mark: when publishing it, the owner deselects "Set as the latest release".

**Review the contents before tagging.** [CODEOWNERS](../../.github/CODEOWNERS) allows changes to `stack/cargo-rattle` and parts of `antt/crates/` to merge without a maintainer reading them. The package ships the first and the compiler links code from the second. The package also includes license and notice files from paths without an owner, as text. Compare the two trees so the review includes changes made while resolving a merge. Set `previous` to the last release tag (for the first release, the last commit the owner reviewed) and `commit` to the commit to tag.

```sh
git diff "$previous" "$commit" -- stack/cargo-rattle antt/crates
git diff --no-renames --name-only "$previous" "$commit" -- rattle antt |
  grep -E '(^|/)(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE|AUTHORS)[^/]*$' |
  grep -vE '(^|/)(tests|examples)/'
```

The second command lists the changed paths that match the package's license selection, including both sides of a rename. Review those changes too.

The owner, who has admin access to the repository, sets up the environment and the key once, in this order:

1. In the repository's settings, under "Environments", the owner makes the environment `release` and sets its limits **before it holds the secret**:
   - "Deployment branches and tags" is set to "Selected branches and tags", with one rule: ref type "Tag", name pattern `v*`. There is no rule for a branch.
   - "Required reviewers" is selected, with the owner as the only reviewer. Any one reviewer in that list can approve a run.
   - "Allow administrators to bypass configured protection rules" is deselected. GitHub selects it by default, and with it an administrator can start a waiting job that nobody approved.

   "Save protection rules" saves them. If the environment is already there, the owner checks the same settings: GitHub makes a missing environment, with no limits, the first time a job names it.
2. In a new folder outside any checkout, `ssh-keygen -t ed25519 -N "" -C openrattle-release -f release` makes `release` (private) and `release.pub`. `-N ""` gives the key no passphrase: `release.yml` could not type one, and says so if the secret holds a key that has one. The environment's limits guard the secret. Nothing guards the file `release`, which is the key for as long as it exists.
3. A pull request sets `RELEASE_KEY` in `tools/install/install.sh` to the contents of `release.pub`, between the single quotes. That one line is the whole change: the tests and `install.yml` put their own key in its place, whatever it holds. A release is tagged at the commit that merged it, or at a later one.
4. Only then does the private half, `release`, go in the secret `RELEASE_SIGNING_KEY` of the environment `release`, and never in a secret of the repository: `release.yml` would sign with a repository secret of that name just the same, and a run on any branch could read it. Once the first `sign` job has passed, the owner deletes the file `release`: from then on no other place holds the key. A key that is lost is replaced through steps 2 to 4.

Anyone can read the limits as GitHub saved them, and the owner does before step 4:

```sh
gh api repos/openrattleorg/rattle/environments/release
gh api repos/openrattleorg/rattle/environments/release/deployment-branch-policies
```

The first must show `"can_admins_bypass": false` and a rule of type `required_reviewers` that names only the owner. The second must show one policy: `"name": "v*"` with `"type": "tag"`.

**Both limits are required, and they come first.** A run uses the workflow files of its own branch or tag. So anyone who may push a branch can change `release.yml` there, take out its checks or print the secret, or add another workflow that names the environment, and start it. Nothing written in a workflow file protects the key. The environment's limits do: GitHub applies them before a job that names the environment starts, and no workflow file can change them. On a ref that is not a tag `v*`, the tag limit refuses every job that names the environment, so no job on a branch gets the key, whatever its workflow file says. On a tag `v*` it refuses nothing, and such a tag can sit on any commit, so there the approval decides: the owner approves only after seeing, on the run's page, that it is on the tag they pushed and at the commit they tagged, and that `package`, `trial`, `macos` and `outside` all passed. `release.yml`'s own checks of the tag cannot stand in for that: a changed file need not have them. A secret stored before both limits are set can be read by a run on any branch until they are, so a key that was stored early is replaced, not kept. The limits guard the key against people who can push. People with admin access to the repository can change them.

**Keep the signing key away from built programs.** Only `sign` names the environment. Both consumers download the same upload by ID with digest verification and accept exactly two regular files. The trial runs on a separate machine after upload, so it cannot rewrite the build folder. Before signing, [verify_package.py](verify_package.py) checks the archive's paths, modes, `VERSION`, library files and license layout, compares the compiler with its digest recorded before the build, compares `cargo-rattle` with a fresh checkout of the tagged commit, and checks the entire archive against the digest recorded before the trial.

**Check which compiler was built.** A tag can have its own Actions cache entries. The cache key covers the compiler sources, including AnTT. A cache hit gives no evidence that two fresh builds agreed. A manual `bootstrap.yml` run with `from=last` can use the cached compiler or build with it. The release skips those runs. Once it reaches a source build it stops on any missing or invalid build record, even if an older build passed. A scheduled or manual run uses the commit's own workflow file. A pull request run can use a different base, and a re-run can reuse artifacts from earlier attempts, so neither qualifies.

The `stages 2 to 5` job records its upload's ID and SHA-256 in the name of its next step. The two builds are compared before the test programs start. Those programs can use the cache, and a later job can replace an artifact under the same name. That cannot change the earlier job's record. The `package` job checks that exactly one live `rattle-<commit>` has the recorded ID, downloads it by ID and checks the zip against the recorded digest. Its summary links the build and gives both the zip's sum and the compiler's.

**A tag can be moved.** The run works on the commit it was started at. `package` and `sign` stop if the tag no longer names that commit, and the draft's notes name `install.sh` by the commit, not by the tag. The draft's target is that commit too: publishing a draft whose tag was deleted meanwhile makes the tag again, and with no target GitHub makes it at the tip of `main`. A tag that was moved is still there, and then the target counts for nothing. So before publishing the draft, the owner checks that the tag is still the commit in its notes. A ruleset that lets only the owner create, move or delete tags `v*` would close this at its source; it is a setting of the repository, so it is the owner's to add.

`release.yml` refuses to sign when the secret is missing, or when its public half is not `RELEASE_KEY`. A tag whose `install.sh` has no key is refused by `package`, before the approval is asked.

## How this is tested

[`test_verify_package.py`](test_verify_package.py) runs the signing job's verifier on small local archives, including a changed compiler with a matching archive checksum and a change after the trial. It runs on both CI platforms.

[`install.yml`](../../.github/workflows/install.yml) runs [`test_install.py`](test_install.py) on clean Linux and macOS runners. It installs a stand-in release signed with a key made for the test, with the script as a file and piped into `sh` as the one command runs it, and plants faults that must each stop the script with nothing installed: a package changed after signing, a `SHA256SUMS` changed after signing, a signature by another key or in another namespace, a missing signature, a missing or doubled line, a link or a path outside the package, and an unknown platform. A script whose download was cut short, at the end of any line, must do nothing. A failed or interrupted swap must put the old package and command links back. The overlap test pauses one install while another runs and checks that the second leaves the first run's staged files alone. The tests put their own key in place of whatever the `RELEASE_KEY` line of `install.sh` holds, so they need no change when the owner writes the real key there, and one of them checks that line as it is in the tree: empty, or one public key. On a clean Linux runner that has a cached compiler (`bootstrap.yml` fills the cache), `install.yml` also makes the real package with `package.sh`, installs it with `install.sh`, and builds and runs hello world with what it installed ([`hello.sh`](hello.sh)). With no compiler cached, a pull request's run passes with a notice that nothing was built, and a run on `main` or by hand fails.

On Linux, [test_comparison.py](test_comparison.py) checks the two compiler choices, the digest of the download and the jobs that signing waits for. It uses local replies and runs no outside project.

[test_compiler.py](test_compiler.py) runs the download step against local API replies. It checks that a newer cached build leaves a source build eligible and that a missing record, conflicting job results or an incomplete list of jobs stops the release.
