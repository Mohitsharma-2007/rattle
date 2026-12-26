# pe

Writes a PE32+ executable (a Windows `.exe`) for x86-64: the counterpart of the ELF writer in `../link`, for step 3 of `rfcs/0190-windows-target.md`. Nothing calls it yet, so no build changes.

| Part | What it does |
|---|---|
| `src/lib.rt` | `Layout::new` gives each section's address from its size, `write` gives the file |
| `src/headers.rt` | DOS stub, signature, COFF and optional headers, section table; the bytes of the debug directory |
| `src/build_id.rt` | the build id: `seal` hashes the finished file and puts the hash in the debug directory |
| `src/imports.rt` | the `.idata` section: DLL names, function names, and the import address table (IAT) that code calls through |
| `src/relocations.rt` | the `.reloc` section: one block of `IMAGE_REL_BASED_DIR64` entries for each page that holds an address |
| `src/mapped.rt` | the headers and import tables of an image whose sections lie at the same offsets in the file as in memory, on pages: the form in which the linker can write its one layout as a PE. Nothing calls it yet |
| `src/tests.rt` | `#[test]`s that read the output back at the offsets of the specification |
| `specs/Lib.antt` | the headers and the relocation table as bytes, in AnTT |
| `check/` | `check.sh`, `planted.sh` and the reader |
| `hello/` | `write_hello PATH` writes a `hello.exe` that prints a line and exits with 7 |

Every header field names the section of Microsoft's "PE Format" specification that it follows. The output is the same on every run: time stamp 0, checksum 0, no Rich header.

## The build id

Every image has a debug directory (data directory 6) with one entry of type 16, `IMAGE_DEBUG_TYPE_REPRO`. It is where Microsoft's linker puts the hash of the file under `/Brepro`, and where antt looks for the build id of the program it runs in (`repro_hash_of` in `antt/crates/antt-elab/src/artifact.rs`). Without it, each process of a Rattle-built antt names itself differently and they cannot read each other's files. The ELF writer does the same with its GNU build id.

- The directory, its 28-byte entry and the 36 bytes of data (a length word, 32, and the hash) are in a section, since Microsoft's `dumpbin` fails with an internal error on a directory that is in none. `write` puts them at the end of `.rdata` (so `.rdata` is always there), and `mapped::tables` after its relocation table, in the last section.
- The entry's `Characteristics`, `TimeDateStamp` and version fields are 0, as in the COFF header: the file has no date.
- The hash is four 64-bit words. Word `i` is the `FoldHasher` of the number `i` and then of every byte of the file, with the hash's own 32 bytes read as zeros. It is fast and not cryptographic, like the ELF build id. The same input gives the same bytes.
- `write` seals the file itself. For an image that `mapped` lays out, the caller joins the pieces and calls `seal(&mut file)`: the hash covers the headers, the sections and the tables, so it needs the whole file. `seal` also fills in the entry's `PointerToRawData`, which only the section table can say.

## What is checked, and what is not

Checked by running, with no Bazel: `check/check.sh COMPILER [OUT]` takes any `rattle` binary and builds everything with its `--unproved` steps. It prints one line for each step and exits with 0 only if all pass. With `ANTT` set to an `antt` binary it also runs the last step.

- The crate's `#[test]`s (`src/tests.rt`), each in a process of its own, as `rattle_test` runs them. They read the output back at the offsets of the specification.
- `check/check_image.py`, a second reader of `hello.exe`, written from the specification with `struct` only. It reads the debug directory and recomputes the build id with its own copy of `FoldHasher`. `objdump -p -h -d` and Windows' `dumpbin /headers /imports /relocations` read the same file.
- `specs/Lib.antt` is accepted by `antt`, and what it defines for the sizes of `hello.exe` equals the file's headers and relocation table.
- `check/planted.sh COMPILER` plants bugs (`SizeOfImage`, an import name, a missing relocation block, and for the build id: the entry's type, the length word, the bytes that are hashed, the directory's size, the data's address, and a file that is never sealed), each in a copy of the crate, and requires that `check.sh` fails with the named tests and the named rule of the reader.
- `hello.exe` runs on Windows x86-64 at a random base address, prints its line and exits with 7: `cmd /v:on /c "hello.exe & echo exit=!errorlevel!"`.

Not proved: no function has a contract, and the crate does not say `#![total]`. The ELF writer's contracts name the model's ELF parser (`WhenLoaded`); Windows has no loader model, so nothing here says what a loader makes of the file. What a proof would have to cover, in order: `put_u16s`/`put_u32s`/`put_u64s` (as in `link/src/elf/format.rt`); `Layout` (addresses are aligned, sections do not overlap, sizes fit in 32 bits); `headers::write` equals `Lib.antt`'s `headers`; `relocations::write` equals `relocation_table`; `imports::write` (no definition in `specs/` yet); and `write` puts each part at its `raw_offset`. For `mapped`: `tables` puts the address table first and makes it a copy of the lookup table, each directory entry points at what it names, and `write_headers` gives one page whose section table is the list that it was given.
