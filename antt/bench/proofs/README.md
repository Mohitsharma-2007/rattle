# Proof benchmark

The exercises and the report reader of the [agent tools RFC](../../../rfcs/0186-antt-agent-tools.md) (#128).

- `exercises/`: five projects of one declaration each, whose body is the hole `?answer`. `answers.json` has a solution and an ill-typed term for each.
- `exercise.py` copies an exercise into an empty folder, with `?answer` filled in or not. `verdict.py` checks a report against the four outcomes that the RFC expects.
- `reader.py` serves one saved report over MCP, read-only (below). `fixtures/` holds the reports that its tests read.

Run the tests from the root of the repository:

```sh
python3 -B -m unittest discover -s antt/bench/proofs -p 'test_*.py'
```

Without the MCP SDK, the tests that go through its client are skipped. Run them with the Python of the virtual environment below.

## Reading a saved report over MCP

`reader.py` lets an editor or an agent look through what one run of `antt report DIR` found, a page at a time, without running AnTT again. It is a local [MCP](https://modelcontextprotocol.io) server on stdio, made with the official Python SDK. It is optional, and nothing else in the repository needs it.

### Installing the SDK

Install the tested release in a virtual environment of its own, outside the checkout:

```sh
python3 -m venv ~/.cache/antt-reader-venv
~/.cache/antt-reader-venv/bin/pip install mcp==2.4.0
```

The reader was written and tested against `mcp` 2.4.0 on Python 3.14 (`TESTED_MCP` in `reader.py`). Under another release it still starts, and says so on standard error.

### Running it

Save the report together with the exit status of the same run. From `antt/`:

```sh
antt report --goals --allow-holes --no-cache -j 2 docs/primer > /tmp/primer.json; echo $? > /tmp/primer.status
```

Then give the MCP client this command to start the server:

```sh
~/.cache/antt-reader-venv/bin/python antt/bench/proofs/reader.py --status "$(cat /tmp/primer.status)" /tmp/primer.json
```

The reader reads the file once, at startup, and keeps it in memory. After a new check, start a new reader. Its snapshot handle is new, so an entry ID from the old report cannot select anything in the new one.

| Tool | Inputs | Result |
|---|---|---|
| `summary` | none | The snapshot handle, AnTT's verdict and whether it is one of the eleven that `antt help` lists, the recorded exit status, `trust.clean`, the number of entries of each kind, and the number of goals that are counted without detail |
| `diagnostics` | `snapshot`, `offset` (0 or more), `limit` (1 to 25) | Entries in the report's order, each with its `id`, `kind`, `code`, module, declaration, location, a preview, the fields that were `shortened`, and its JSON pointer in the report. Also `next_offset`, which is null on the last page |
| `detail` | `snapshot`, `entry` (0 or more) | One entry whole, as AnTT wrote it, under `native`. An error or a stop also has `term_table`: how many terms it lists, how many of them AnTT left out for size, and how many it cut |

The entries are, in order: what the run `caught` (panics of AnTT's own), then for each module its `stop`, and each declaration's `error`s, `obligation`s, `goal`s and `note`s. Their `code` is AnTT's own word: the kind of an error, stop or note, the ID of a goal or obligation (`unit_right₂/?0`), and, for a caught panic, the run it happened in (`during`). The preview of an unreachable goal gives the face that can never hold.

### Limits

- The budgets come from the RFC. The input can be up to 16 MiB. One response can have up to 64 KiB of structured content, counted as compact UTF-8 JSON, and its text block repeats the same JSON. Each string of a `diagnostics` entry is cut to 256 characters and ends in `…` when it is cut. A page holds fewer entries to stay within the budget. A detail is never cut: one over 64 KiB is a tool error that gives its JSON pointer and a `jq` path to read it from the saved file instead.
- The goals of a module that is only imported are counted, not shown. The reader never opens a source file that a report names.
- It reads the document of `antt report DIR` only, not that of `antt report FILE`.
- Library-level findings (`not_checked`, `files_that_are_no_modules`), header warnings and `over_refused_bodies` have no entries. Read them in the saved file.

### What it refuses

At startup, with exit status 2, a message on standard error and nothing on standard output:

- A missing or empty report: antt wrote no document, so its exit status and standard error say what happened.
- A file that is not a regular file, is over 16 MiB, is not UTF-8, or is not JSON. That includes a key given twice in one object and `NaN`.
- A document that is not a project report, or whose parts have the wrong types.
- Statuses that contradict each other: a recorded status that differs from the report's `exit_status`, status 0 with a verdict that is not one of AnTT's three `accepted` words, or another status with a verdict that begins with `accepted`. So an unknown verdict never stands beside a passing status. With a failing status it is shown, and `verdict_known` is false.

As a tool error, while it runs: a handle from another run of the reader, an offset or entry past the end, a `limit` outside 1 to 25, any argument that a tool does not take (a path, a command, an option), and a detail over the budget.

### Boundaries

- **A saved report can be fabricated.** Anyone who can write the file can make it say anything. The reader checks the document's shape and that its statuses agree, not that AnTT wrote it. It has no authority to accept a proof. It writes no artifact, never touches AnTT's cache and runs no command. Only a fresh strict check by AnTT decides whether a proof stands: no `--allow-holes`, no cache, exit status 0, the verdict `accepted` and clean trust. That check is step 3 of the RFC, and it is not here.
- **Every string in a report is data.** A message, a name or a goal can hold text aimed at the agent. The reader passes it on as JSON, and the server's instructions say that it is never an instruction.
- **A snapshot handle identifies a view.** It grants no permission.
- **What the reader trusts:** the person who starts it, who chooses the file and the status on its command line; the Python that runs it; and the SDK.
- **No tool takes** a path, a command, an environment variable, a URL or an option for AnTT. Only protocol messages go to standard output.

### The fixtures

The reports in `fixtures/` are what `antt report` wrote, unedited (the build is in each one's `antt.kernel_build`). The tests that need a case AnTT does not produce on such small projects edit a copy in memory. To make the reports again, from `antt/`:

```sh
antt report --goals --allow-holes --no-cache -j 2 docs/primer > bench/proofs/fixtures/primer.json   # exit 0
cd bench/proofs/fixtures/projects
antt report --goals --allow-holes --no-cache -j 1 faces > ../faces.json   # exit 0
```

- `swap-starter.json` and `swap-wrong.json`: `exercise.prepare` copies `exercises/swap` into empty folders named `swap_starter` and `swap_wrong`, the second with the term `p`. Then `antt report --goals --no-cache -j 1 swap_starter`, from their parent folder, exits with 1, and so does the same command for `swap_wrong`.
- `dependency.json`: copy `projects/dependency` to `/tmp/antt-reader-fixture/dependency`. In that folder, `antt report --goals --allow-holes --no-cache -j 1 app/src` exits with 0. A library's source root makes AnTT write absolute paths, and the copy keeps the checkout's path out of the file. With that root, the module `dep` is reached by import only, so its hole is counted without detail.

The `STATUS` table in `test_reader.py` holds the exit status of each.

The projects and the exercises have holes on purpose, so the project gate leaves them to `cargo test -p antt --test proof_bench`, which holds each to its holes and to nothing else, and each exercise filled with its solution to being admitted in full.
