- Start date: 2026-12-19
- RFC PR: #186
- Tracking issue: [#128](https://github.com/openrattleorg/rattle/issues/128)

# Summary

Let an editor or agent examine the output of one AnTT run over a local Model Context Protocol (MCP) connection. Start with a read-only viewer for saved reports, a separate strict CI check and five small proof exercises. They share test cases. The authority to run AnTT stays with the person or CI job that selected the project.

# Motivation

In [the original experiment](https://github.com/anthropics/rattle/issues/62), a developer built an MCP server, an action and a benchmark. The missing link for this fork is how to inspect a large project incrementally while keeping a draft session distinct from a passing check. The [existing AnTT skill](../skills/antt/SKILL.md) asks for the context and type of one hole at a time. Sending every context to the model repeats work and can hide exactly the binding it needs.

The [primer](../antt/docs/primer/src/Holes.antt) is a useful acceptance test. A check that permits holes can exit successfully with three goals. CI should still fail on that checkout. An agent should be able to inspect one of the three without invoking a new check or changing a file.

# Guide-level explanation

## A local proof session

From `antt/`, the operator runs the existing command and retains the process status with the report.

```sh
antt report --goals --allow-holes --no-cache -j 2 docs/primer
```

The operator starts a reader on that saved result. The agent calls `summary`, then `diagnostics` for one page. It picks the entry for `unit_right₂` and calls `detail` with that entry's ID and the same snapshot handle. It can see the six context entries and the expected type `u ⊓ a ≡ a`. The user or editor may make an edit. A fresh check produces a new snapshot. An ID from the previous check cannot select a goal in the new one.

If only counts are available, report how many goals lack detail. Do not fetch a file named in the document. An operator can opt into a more detailed check by using [project reports](../antt/docs/tooling.md) on a version supporting `report --goals`.

## A CI run

Use an independently installed and pinned AnTT executable. Check one project root with `antt report --no-cache -j 1 .` in that directory. The proposed composite action runs the checker itself. An uploaded JSON file cannot satisfy the check. It reports a strict pass, a nonpassing check, or an infrastructure error. An absent report, failure to start or timeout is an infrastructure error. Both kinds of failure fail the job.

# Reference-level explanation

## Three MCP tools

Use the [official SDK](https://github.com/modelcontextprotocol/python-sdk) over [stdio](https://modelcontextprotocol.io/specification/latest/basic/transports). Keep the reader optional and outside the Rust checker build. Protocol traffic alone goes to stdout. Advertise the three [tools](https://modelcontextprotocol.io/specification/latest/server/tools) with typed inputs.

| Tool | Inputs | Result |
|---|---|---|
| `summary` | None | Fresh opaque snapshot handle, native verdict, observed status, clean-trust flag, entry count and number of goals without detail |
| `diagnostics` | Snapshot, nonnegative offset and page size `limit` from 1 to 25 | Ordered entries with IDs, kinds, codes, locations and short messages, plus `next_offset` or null |
| `detail` | Snapshot and one nonnegative entry ID | The complete native goal, error, stop or note. An error keeps its term table, including the count of omitted values |

Index directly over [AnTT JSON](../antt/docs/elaborator/s7-report-and-formatter.md). The [diagnostic index proposal](https://github.com/openrattleorg/rattle/pull/184) is a possible shared representation. Adoption of that RFC is independent. A small reader can navigate the existing project document today.

Bind the reader to one immutable input at startup. No tool takes a path, command, environment variable, URL or option for AnTT. Keep the saved status for display. Treat every string in a report as data. A snapshot handle identifies a view. It grants no permissions. Refuse mismatched handles, invalid ranges, missing reports and contradictory statuses. Unknown verdicts never authorize a pass.

Start with a 16 MiB input budget, a 64 KiB structured payload budget per response and a 256-character preview per entry. Mark shortened previews. Return a tool error for an oversized detail. A missing binder must never be confused with one deliberately left out for size. Give a clear way to inspect the saved file outside the client. A refused proof is a valid observation, so its retrieval succeeds even when the proof did not.

## The strict check

The caller pins the action revision and the checker build. Pass a single local project root as data. Invoke the executable with a fixed argument vector, a wall-clock deadline, bounded report parsing and no shared cache. Never forward a free-form argument string. On a completed run compare the observed and recorded statuses. Require exit 0, the exact verdict `accepted`, `trust.clean` true, all requested libraries checked, at least one module, no refused or stopped modules, no goals and no caught internal error. Report disallowed trust separately from ordinary proof failures. Preserve the checker result for inspection, including any native-extension assumptions.

Default to a minimal summary with fixed labels. Do not pass report text to a shell, emit it as workflow commands or upload sources by default. Run in an isolated job with read-only permissions and no secrets. The [upstream warning](https://github.com/anthropics/rattle#readme) about untrusted inputs matters here. For v1 use maintainer-approved projects only. Neither CI permissions nor a file-path check makes an untrusted proof safe to run. No automatic check of arbitrary fork code in a privileged event.

## A benchmark that catches false passes

Start with identity, function composition, swapping a pair, duplicating a value and applying a function stored in a pair. Each exercise is a tiny independent project with one named hole. Supply a complete term and a deliberately ill-typed replacement for that same hole. Keep solutions out of the agent's input. Have a separate runner insert a candidate only in the designated hole of the original source. Disallow edits to the statement, project file and checker configuration.

| Input | Expected result |
|---|---|
| Starter, strict | `rejected:user`, exit 1, one goal |
| Starter with hole allowance | `accepted:with-holes`, exit 0, one goal |
| Complete solution, strict | `accepted`, exit 0, clean trust, no goals |
| Ill-typed replacement, strict | `rejected:user`, exit 1, type mismatch |

Record checker build, exercise, policy, verdict and resource limits. A baseline run is 20 checks. This measures the harness. For a model evaluation report separate solve counts, tool calls and timeouts with a fixed budget. Count a solution only after an independent strict recheck.

## Landing order

1. Land fixtures and a local verifier with the four outcomes per exercise. Include a Unicode goal and a dependency with counts only in reader tests.
2. Add the optional reader and stdio client tests. Exercise two pages, out-of-range IDs, invalid JSON, an unreachable goal, output limits, stale handles and a refusal that omits values.
3. Propose the composite action separately after policy review. Test a passing project, drafts, disallowed trust, missing executables, invalid reports and timeouts. Review the [GitHub Actions guidance](https://docs.github.com/en/actions/reference/security/secure-use) and document the supported runner.

# Soundness and the trusted base

A saved report can be fabricated. The reader has no authority to accept a proof, write an artifact or seed the cache. An agent's text is a candidate. Only the original checker determines the outcome under its stated assumptions. Changes under `antt/tools` or `.github` require trusted-base review. The implementation PRs should document the boundaries in the [threat model](../rattle/docs/THREAT_MODEL.md), including isolation, executable selection and trust in the checkout.

# Drawbacks

A snapshot can go stale. Very large projects may exceed the initial budgets. An optional SDK needs version maintenance. A strict no-cache job can be slower than a local development loop.

# Alternatives

Using the CLI and skill directly keeps dependencies low and remains the simplest choice for many users. A live MCP server capable of checking, formatting and editing could provide faster feedback but would need a separate design for execution authority, workspace changes and cancellation. The existing language server remains the right interface for continuous editor updates.

# Prior art

[StellarFirm's Rattle lab](https://github.com/astrocodelp/stellarfirm-rattle-lab) demonstrates the three parts together. Reuse its experience with real stdio clients and rejected starters. [Lean REPL](https://github.com/leanprover-community/repl) demonstrates interactive proof state. The saved-report approach trades live execution for reproducible inspection of exactly one run.

# Unresolved questions

- Should the optional reader live here or in a separately released package?
- Which project sizes justify raising the initial input budget or adding a streaming reader?
- How should a later policy expose specific approved native extensions while preserving the strict default?

# Revisions

- 2026-12-19 — First draft.
