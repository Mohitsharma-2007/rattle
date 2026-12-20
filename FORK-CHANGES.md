# What this fork changes in upstream's files

Open Rattle adds files freely, but every file it **edits, renames or deletes** from [anthropics/rattle](https://github.com/anthropics/rattle) is listed here with the reason. Each one can conflict when we merge upstream, and Apache 2.0 section 4(b) asks that changed files say so.

Rules:

- Prefer a new file to an edit of an upstream file: wrap, don't edit.
- An edit, rename or delete of an upstream file adds or updates its row here in the same PR. `.github/scripts/fork_changes.py` checks this list against the real diff from upstream.
- When upstream takes one of these changes, the row goes away.

| File | Change | Why |
|---|---|---|
| `AGENTS.md` | edited | Point agents at this fork's process and checks |
| `CLAUDE.md` | edited | This fork's merge rules: topic branch, PR, CI, merge commit |
| `NOTICE` | edited | Upstream's notice kept; a paragraph saying this is a community fork added |
| `README.md` | edited | Fork name, how to contribute, roadmap and governance links |
| `rattle/REPO.bazel` | edited | `tests/packages` is a module of its own (#69) |
| `rattle/docs/REFERENCE.md` | edited | How to use a package through Buzztail (#69) |
| `rattle/examples/zlib/benchmark/README.md` | edited | Document the warm-up for large files (#90) |
| `rattle/examples/zlib/benchmark/time-batch.js` | edited | Warm up even when every partner file is at least 12 MiB (#90) |
| `rattle/library/std/README.md` | edited | Say the resolver keeps a nameserver whose IPv6 address has a zone (#148, #105) |
| `rattle/library/std/src/net/dns/settings.rt` | edited | Read a nameserver's zone as its scope id instead of skipping the line (#148, #105) |
| `rattle/library/std/tests/system/dns/messages.rt` | edited | Test a nameserver with a zone (#148) |
| `rattle/library/std/tests/system/dns/messages.txt` | edited | Expected output for that test (#148) |
| `antt/.gitignore` | edited | Ignore the marker files the tool self-tests use |
| `antt/Cargo.lock` | edited | Dependency for reading the macOS build id; `antt-meter` uses `antt-process-sys` on Windows |
| `antt/crates/antt-cli/src/lib.rs` | edited | Include proof goals in project JSON reports on request (#127) |
| `antt/crates/antt-tactics/src/grind/shown.rs` | edited | Show inputs before derived subterms in short counterexamples (#91) |
| `antt/crates/antt/tests/grind.rs` | edited | Check that a deciding field survives the value limit in text and JSON (#91) |
| `antt/crates/antt/tests/cli_flags.rs` | edited | Check that report accepts the goals flag (#127) |
| `antt/crates/antt/tests/cli_report_project.rs` | edited | Check project goals against file reports and over the cache (#127) |
| `antt/docs/tooling.md` | edited | Document how to read a project's goals in one run (#127) |
| `antt/README.md` | edited | macOS cache support, the gate CI runs, Linux and ARM64 notes |
| `antt/crates/antt-cli/src/lib.rs` | edited | `antt check` writes the project YAML templates a repository lacks |
| `antt/crates/antt/build.rs` | edited | Windows: ask the linker for a hash of the program, the build id there (#16) |
| `antt/crates/antt-elab/src/tests/modules.rs` | edited | Exercise the stack limit with and without incremental compilation and check the reason for refusal |
| `antt/crates/antt-elab/src/interface.rs` | edited | Windows: read at a place with `seek_read` (#16) |
| `antt/crates/antt-elab/src/session/below.rs` | edited | Windows: no folder can be held open, so one counts as such (#16) |
| `antt/crates/antt-values/src/raw.rs` | edited | Windows: the five memory calls over `VirtualAlloc`, behind the code that Unix runs; a test in steps of 64 KiB (#16) |
| `antt/docs/overview.md` | edited | Say this fork takes contributions (upstream does not) |
| `antt/crates/antt-core/tests/core/shown.rs` | edited | Skip the `/dev/full` case off Linux: macOS and Windows have none |
| `antt/crates/antt-core/tests/core/forged.rs` | edited | Windows: leave out file names that it does not have |
| `antt/crates/antt-core/tests/core/honest.rs` | edited | The same, and `mkfifo` |
| `antt/crates/antt-core/src/lib.rs` | edited | Windows: the proved kernel runs there too (#16) |
| `antt/crates/antt-core/tests/common/mod.rs` | edited | Windows: no `timeout` of coreutils |
| `antt/crates/antt-elab/Cargo.toml` | edited | Dependency for reading the macOS build id |
| `antt/crates/antt-elab/build.rs` | edited | Stamp the source state, so the cache can tell builds apart |
| `antt/crates/antt-elab/src/artifact.rs` | edited | Use the Mach-O `LC_UUID` as the build id on macOS (trusted base: the cache identity) |
| `antt/crates/antt-lsp/src/server.rs` | edited | No `..` in the URI of a definition (#43); read `file:/a` and `file://localhost/a` as local paths (#44) |
| `antt/crates/antt-lsp/src/server.rs` | edited | No `..` in the URI of a definition (#43); no answer for a position that the text does not have (#42) |
| `antt/crates/antt-lsp/src/position.rs` | edited | Bound repeated UTF-16 prefix scans on long lines with sparse checkpoints (#94) |
| `antt/crates/antt-lsp/src/server.rs` | edited | Reuse the line index across requests and unchanged saves (#94) |
| `antt/crates/antt-lsp/src/tests.rs` | edited | Check UTF-16 positions on long lines and index replacement after edits (#94) |
| `antt/crates/antt-elab/Cargo.toml` | edited | Dependency for reading the build id on macOS and Windows |
| `antt/crates/antt-elab/build.rs` | edited | Stamp the source state, so the cache can tell builds apart; on Windows as on macOS |
| `antt/crates/antt-elab/src/artifact.rs` | edited | Use the Mach-O `LC_UUID` as the build id on macOS, and the hash of `/Brepro` on Windows (trusted base: the cache identity) |
| `antt/crates/antt-lsp/src/server.rs` | edited | No `..` in the URI of a definition (#43) |
| `antt/crates/antt-lsp/src/server.rs` | edited | URIs of paths with a drive letter (#289) |
| `antt/crates/antt-lsp/src/tests.rs` | edited | Tests for the changes to `server.rs` |
| `antt/crates/antt-lsp/src/tests.rs` | edited | Test for the URIs of paths with a drive letter (#289) |
| `antt/crates/antt-refiner/src/call.rs` | edited | Follows the rename of `con.rs` (#33) |
| `antt/kernels/judge/miri-checked` | edited | The record of the Miri run over the changed `raw.rs` (#16) |
| `antt/kernels/judge/src/conv.rs` | edited | Windows: a test of a heap larger than the kernel ever takes there is ignored (#16) |
| `antt/kernels/judge/src/raw.rs` | edited | Windows: the five memory calls over `VirtualAlloc`, behind the code that Unix runs (#16) |
| `antt/kernels/proved/miri-checked` | edited | The record of the newest run |
| `antt/kernels/proved/store/src/raw.rs` | edited | Windows: `mmap`, `munmap` and `madvise` over `VirtualAlloc` and `VirtualFree`, behind the calls that Unix makes, so `antt-core` links there, and the bytes that may still be committed, so a heap grows as it is used (#16) |
| `antt/kernels/proved/store/src/hint.rs` | edited | Windows: what may still be committed limits a heap (#16) |
| `antt/kernels/proved/store/src/life/tests.rs` | edited | The test under `ulimit` is for Unix |
| `antt/kernels/proved/tests/ulimit.rs` | edited | These tests are for Unix |
| `antt/kernels/proved/store/src/raw/tests.rs` | edited | Tests of a large heap after a reset, and of the steps on Windows |
| `antt/mathlib/GUIDE.md` | edited | Say that the module for `Con` is `Names.Con_` (#33) |
| `antt/mathlib/third_party/mathlib/src/Names/Con.antt` | renamed to `Names/Con_.antt` | `CON` is a reserved name on Windows, so the file could not be checked out there (#33) |
| `antt/tools/agda2antt/src/emit/mod.rs` | edited | Override file names escape the characters Windows refuses (`*` as `%2A`) (#33) |
| `antt/tools/agda2antt/src/main.rs` | edited | Look overrides up by the escaped file name (#33) |
| `antt/third_party/cubical/overrides/Cubical.Hits.Pushout.Properties/pushout_iso*.antt` | renamed to `pushout_iso%2A.antt` | `*` cannot stand in a file name on Windows (#33) |
| `antt/port/cubical/overrides/Cubical.Hits.Pushout.Properties/pushout_iso*.antt` | renamed to `pushout_iso%2A.antt` | The link to the file above, renamed with it (#33) |
| `antt/third_party/cubical/src/Cubical/Hits/Pushout/Properties.antt` | edited | The comment naming the override file gives its new name (#33) |
| `antt/crates/antt-refiner/src/con.rs` | renamed to `constructors.rs` | `CON` is a reserved name on Windows, so the file could not be checked out there (#33) |
| `antt/crates/antt-refiner/src/lib.rs` | edited | Follows the rename of `con.rs` (#33) |
| `antt/crates/antt-process-sys/src/lib.rs` | edited | macOS support for process limits; Windows: `pid_alive` by `OpenProcess`, the unix-only calls gated; the running program's image on Windows; what a process and the machine hold of memory there |
| `antt/crates/antt-meter/src/lib.rs` | edited | Windows: read with `seek_read`, so the crate builds there; `--process-memory` and its default limit work there |
| `antt/crates/antt-meter/Cargo.toml` | edited | Windows: depends on `antt-process-sys`, which asks what the process holds |
| `antt/crates/antt-appendvec/miri-checked` | edited | New Miri record for the Windows `reserve.rs` (Miri run by @AlxcBTW, #83) |
| `antt/crates/antt-appendvec/src/reserve.rs` | edited | Windows: reserve and commit with `VirtualAlloc`, the system calls behind a per-OS `sys` module |
| `antt/docs/debug-only-checks.md` | edited | The `reserve.rs` row follows the release into the per-OS `sys` module |
| `antt/crates/antt/tests/cli_cache_on_trust.rs` | edited | Skip the `/dev/full` case off Linux |
| `antt/crates/antt/tests/cli_streams_that_cannot_be_written.rs` | edited | Skip the `/dev/full` and `ulimit -v` cases on macOS |
| `antt/devloop.sh` | edited | `DEVLOOP_SERIAL=1`, so the landing gate fits a 16 GB free runner |
| `antt/docs/README.md` | edited | Index rows for the macOS build page, the first-proof tutorial and the Windows build id |
| `antt/devloop.sh` | edited | `DEVLOOP_SERIAL=1`, so the landing gate fits a 16 GB free runner; a Miri record as `miri.sh` writes it in this tree is taken |
| `antt/docs/README.md` | edited | Index rows for the macOS build page and the first-proof tutorial |
| `antt/tools/long-mismatches/long_mismatches.py` | edited | Self-test stand-ins signalled by a marker file, not an environment variable |
| `antt/tools/paste-back/paste_back.py` | edited | Same as above |
| `antt/tools/sketch-sweep/sweep.py` | edited | Its self-test passes on macOS |
| `antt/tools/par-tests/par_tests.py` | edited | Reject empty paths for `--ignored` and `--without` before running tests (#146) |
| `x86-model/x86-examples/nginx/run.sh` | edited | Stop the server only if the pid that the guest wrote is a process of this run (#97) |
| `x86-model/x86-examples/doom/run.sh` | edited | Keep the guest's frame names whole and out of `mv`'s options, and replace its links rather than follow them (#97) |
| `x86-model/x86-run/host.c` | edited | A forked runner drops the timers it copied, and `signal` is atomic, since `watch` reads it while the runner sets it (#136) |
| `x86-model/x86-run/timers.c` | edited | `forget_timers`, for a forked runner (#136) |
| `x86-model/x86-run/timers.h` | edited | Declare `forget_timers` (#136) |
| `antt/crates/antt-cli/src/lib.rs` | edited | `antt interface` replaces nothing at FILE or FILE.record but its own interface and record, or a link (#103) |
| `antt/crates/antt/tests/cli_interface.rs` | edited | A test for the change to `antt interface` (#103) |
| `antt/docs/tooling.md` | edited | Say which files `antt interface` will not write over (#103) |
| `antt/docs/core-checker.md` | edited | The proved kernel runs on Windows too |
| `antt/crates/antt-cli/src/lib.rs` | edited | `antt help NAME` for no command is a usage error, as `antt NAME --help` is (#130) |
| `antt/crates/antt-cli/src/lib.rs` | edited | Help says that `--process-memory` works on Windows |
| `antt/crates/antt-cli/src/lib.rs` | edited | `antt info` takes a path with a drive letter (#289) |
| `antt/docs/layout.md` | edited | The memory limit works on Windows too |
| `antt/docs/packaging.md` | edited | What `antt-process-sys` asks on Windows |
| `antt/crates/antt/tests/cli_flags.rs` | edited | A test for `antt help NAME` with no such command (#130) |
| `antt/README.md` | edited | The `Bag` example in the form `antt fmt` writes (#135) |
| `antt/docs/images/example-dark.svg` | edited | The `Bag` example in the form `antt fmt` writes (#135) |
| `antt/docs/images/example-light.svg` | edited | The `Bag` example in the form `antt fmt` writes (#135) |
| `antt/docs/primer/src/Snippets.antt` | edited | Drop three unused imports (#132) |
| `rattle/compiler/cli/rattle/src/inputs.rt` | edited | Hash only the value of `--env` that counts, the last (#122) |
| `rattle/logic/floats/antt-project.json` | edited | Enable the `char` and `string` extensions its mounted libraries use (#131) |
| `rattle/compiler/resolve/src/attributes.rt` | edited | `#[inline]` takes one lone word at most, and only once (#121) |
| `rattle/compiler/resolve/tests/src/errors.rt` | edited | Tests for malformed and repeated `#[inline]` (#121) |
| `rattle/compiler/syntax/expand/src/erase/attribute.rt` | edited | Accept boolean values in inert attributes and require each literal to fill the entire value (#101) |
| `rattle/compiler/syntax/expand/src/fragment.rt` | edited | Share the literal check with inert attribute erasure (#101) |
| `rattle/compiler/syntax/expand/tests/src/lib.rt` | edited | Register regression tests for inert attribute values (#101) |
| `antt/mathlib/README.md` | edited | Require Python 3.11.6+, as 3.10's process pool can hang `check.py` (#106) |
| `rattle/bootstrap/recheck/caches.sh` | edited | List every cache a recheck needs, built compiler logic or not (#107) |
| `rattle/compiler/backend/codegen/quick/src/sweep/sets.rt` | edited | Drop a repeated `#[inline(always)]` so the compiler's own sources pass the repeated-attribute rule (#121) |
| `rattle/compiler/types/src/well_formed/view.rt` | edited | Drop a repeated `#[inline]` so the compiler's own sources pass the repeated-attribute rule (#121) |
| `rattle/compiler/interpreter/src/machine/memory.rt` | edited | Register lazy static allocations by address (#215) |
| `rattle/compiler/syntax/specs/Grammar/Types.antt` | edited | Hint bracket before a char literal; `for` before a quoted token is not a bound (#210) |
| `rattle/compiler/syntax/specs/Hints.antt` | edited | Hint bracket before a char literal; `for` before a quoted token is not a bound (#210) |
| `rattle/compiler/syntax/specs/Internal/Tests.antt` | edited | Hint bracket before a char literal; `for` before a quoted token is not a bound (#210) |
| `rattle/compiler/syntax/src/parser/hints.rt` | edited | Hint bracket before a char literal; `for` before a quoted token is not a bound (#210) |
| `rattle/compiler/syntax/src/parser/types.rt` | edited | Hint bracket before a char literal; `for` before a quoted token is not a bound (#210) |
| `x86-model/x86-run/confine.c` | edited | A zero-length socket address names no peer (#208) |
| `antt/crates/antt-tactics/src/grind/equal.rs` | edited | Grind peels char and text literals (#211) |
| `antt/crates/antt-tactics/src/grind/witness.rs` | edited | Grind builds record witnesses field by field (#217) |
| `rattle/compiler/syntax/lemmas/Grammar/Items.antt` | edited | impl blocks that start with a qualified path (#219) |
| `rattle/compiler/syntax/specs/Grammar/Items.antt` | edited | impl blocks that start with a qualified path (#219) |
| `rattle/compiler/syntax/specs/Internal/Productions/Items.antt` | edited | impl blocks that start with a qualified path (#219) |
| `rattle/compiler/syntax/src/parser/items.rt` | edited | impl blocks that start with a qualified path (#219) |
| `rattle/compiler/syntax/tests/src/items.rt` | edited | impl blocks that start with a qualified path (#219) |
| `antt/crates/antt-text/src/copy.rs` | edited | copier writes Path as Printer does in core text (#441) |
| `x86-model/x86-run/docs/DETAILS.md` | edited | x86-run bars TIOCSTI keystroke injection (#455) |
| `rattle/compiler/backend/refinement/linux/tests/src/lib.rt` | edited | Add the missing copyright and SPDX header (upstream #266) |
| `rattle/compiler/backend/refinement/x86/tests/src/lib.rt` | edited | Add the missing copyright and SPDX header (upstream #266) |
