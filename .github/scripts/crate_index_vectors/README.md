# Vectors for the package index

These files are the format of the package index (`rfcs/0554-package-index.md`) as data. `crate_index.py` and its test read them. `stack/cargo-rattle` and the website builder pass the same files, so the three agree on what a valid index is.

Every file is ASCII, and a `.gitattributes` here switches off line-end conversion, since some vectors are about `\r` and byte order marks.

| File | What it is |
|---|---|
| `valid/` | An index folder: `config.json`, `reserved.txt`, `hosts.txt`, `packages/ht/http.json`, which is the RFC's example, byte for byte, and `packages/as/ascii.json`, the package that the example requires. Every line is valid, and every case below starts from this folder. |
| `cases.json` | A list of cases for the validator (V1 to V3). Each has an `expect`. |
| `build.json` | A list of cases for the record builder. |

## `cases.json`

A case is an object with these keys. A case that adds a new name uses `latin`, since `ascii` is in `valid/`.

- `id`, `rule` (V1, V2 or V3, as in the RFC), `note`: for people.
- `command`: `check` (the default) or `lint`.
- `old_change`: edits to `valid/` that make the old index. Default: none.
- `change`: edits to the old index that make the new one.
- `author`, `approved`, `approved_logins` (the id of each approver, as text, and the login that GitHub gave it), `recent_new_names`, `author_login`: what the bot knows (see the top of `crate_index.py`). Only `check` has them.
- `needs`: `disk` (the case is about a folder, so run it on one), `symlink` (needs symbolic links) or `mode` (needs the executable bit). Skip a case whose need you cannot meet.
- `expect`: `{"status": "ok"}`, or `{"status": "refuse" or "hold", "code": CODE}`.

`old_change` and `change` map a path to one of:

| Value | Meaning |
|---|---|
| `null` | the file is deleted |
| a string | the file has exactly this text (UTF-8) |
| `{"append": TEXT}` | the file's bytes, then TEXT. `repeat` appends it that many times |
| `{"append_hex": HEX}` | the same with bytes, for text that is not UTF-8 |
| `{"executable": true}` | the same bytes, with the executable bit set |
| `{"symlink": TARGET}` | a symbolic link to TARGET |

To use a case: copy `valid/` to two folders, apply `old_change` to the first and `change` to the second as above (a path that ends in `/` or has new folders needs them made), and check. `check` runs V1 to V3 on the two folders with the case's arguments, and `lint` checks the whole new folder on its own. The verdict must have the status and code in `expect`. The code is the contract. The words of a reason are not, since a reader may phrase them as it likes, but they must name the file and the line or field.

A change can break more than one rule, so the vectors fix the order in which `crate_index.py` looks, and a case expects the first reason in it: the trees (links, depth); the count of changed files; the path and the name in it; the file at main (as an index that is itself valid); the old bytes as a prefix; the lines of the new file, in line order, each by size, UTF-8, line ends, JSON, keys, fields and compact form, then the file's rules (first record, duplicates, yanks); the allowed set of lines; V2; V3. A reader that finds another reason first is correct about the RFC but says something else than the others do, so make it look in this order.

## `build.json`

A case has a `manifest` (an object) or a `manifest_text` (the manifest as text, for ones that are not valid JSON or have a key twice), `args` (`url`, `sha256`, `size`, `license`, and optionally `description` and `repository`) and an `expect`. Either `{"line": TEXT}`, the exact index line with its newline that the builder writes, or `{"status": "refuse", "code": CODE}`.

The first two cases rebuild the RFC's example lines for 0.1.0 and 0.1.1 from their manifests. They equal lines 2 and 3 of `valid/packages/ht/http.json`.

## Reason codes

`python3 .github/scripts/crate_index.py --explain` prints every code with its rule and its meaning. The test fails if a code has no vector here, or if the program has a code that the table lacks.
