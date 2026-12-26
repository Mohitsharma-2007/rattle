- Start date: 2026-12-19
- RFC PR: #184
- Tracking issue: [#127](https://github.com/openrattleorg/rattle/issues/127)

# Summary

Give tools a small, versioned index of diagnostics from one run. A client can locate an error or an open goal, find its full details in the original report, and tell how the run ended without parsing a sentence. Start with a local adapter over AnTT project reports. Add a Rattle producer at the point where the driver still has typed errors. Both producers are opt-in.

# Motivation

[The original request](https://github.com/anthropics/rattle/issues/64) asks how an agent can tell what failed and which assumptions are available. [Project goals](https://github.com/openrattleorg/rattle/pull/166) give AnTT that detail, but a client still has to understand the layout of a whole session. The report fixtures have 255 goals in 54 modules on `dd53502f0`. A client fixing one hole should be able to request just its context.

There is also a trap for CI. In the [primer](../antt/docs/primer/src/Holes.antt), allowing holes gives exit 0 with three unfinished proofs. Without that allowance the report says `rejected:user` even though `trust.clean` is true. Either field alone can mislead a client.

# Guide-level explanation

From `antt/`, run the existing checker and retain its exit status alongside its output.

```sh
antt report --goals --allow-holes --no-cache -j 2 docs/primer
```

A client asks the adapter for the index, then follows one reference into the same report. Here is the proposed entry for the second hole, with the module position from one run. A different run may assign a different position.

```json
{
  "id": 1,
  "kind": "goal",
  "severity": "info",
  "code": "antt.open-goal",
  "declaration": "unit_right₂",
  "span": {"file":"docs/primer/src/Holes.antt","bytes":[765,770]},
  "message": "u ⊓ a ≡ a",
  "detail": "/modules/87/declaration_reports/1/goals/0"
}
```

Following that pointer gives the goal's name `rest`, its local binders and its boundary. Two declarations can use the same hole name. Use the run and entry ID for selection. A user edit starts a new run.

# Reference-level explanation

## Wire format

One UTF-8 JSON object per completed producer call. The adapter returns it separately from the native report. The human CLI keeps its current default. Associate an index with exactly one native report, for example by keeping both in the same process under a fresh opaque handle. Never pair two files by their names alone. For the first version, these fields are required.

| Field | Meaning |
|---|---|
| `schema` | Exact string `openrattle.diagnostics/1` |
| `tool` | `antt` or `rattle` |
| `exit_status` | The observed nonnegative process exit code |
| `verdict` | The producer's original verdict string, or null when it has none |
| `trust_clean` | AnTT's `trust.clean`, or null when unavailable |
| `omitted_goals` | Number of goals counted without details, or null if unknown |
| `diagnostics` | Ordered array of entries with the keys in the example |

An ID is the zero-based entry position within this document. Keep distinct entries at the same location. Kinds are `error`, `note`, `goal` and `stop`. Severity is `error`, `warning` or `info`. The two axes let an open goal stay a goal under either hole policy. The message is display text, possibly abridged. A goal uses its expected type's glued spelling, or null if unavailable. An error prefers its summary. The full native record remains available. A missing declaration, location, message, code or detail is null. A span gives the producer's path and a half-open range of zero-based UTF-8 byte offsets. Preserve host handles and other coordinates in native detail. Never use a reported path as permission to open a file.

`detail` is a [JSON Pointer](https://www.rfc-editor.org/rfc/rfc6901) into the associated, immutable native document. No URL lookup. Reject unknown or stale IDs. A transport may page the index, binding its cursor to that snapshot. Return an explicit size error if a requested detail exceeds its budget. Do not silently drop hypotheses. An editor maps offsets to its negotiated position encoding using the corresponding text.

## Producer rules

1. **AnTT.** Walk modules in report order. Index a module's stop, then each declaration's errors, goals and notes in that order. A stop has a null code in v1. A note uses its prefixed kind, if known, and is informational unless marked as a warning. Use the error's `matter.code` under the `antt.` prefix when present. Keep the error's term table together with its structured finding. A report that says `more: 9` has omitted nine terms. Never infer their values. Use `antt.open-goal` for holes, even when the expected type is null for an unreachable face. Use the goal's own span. Count withheld details as the sum of `goal_count - len(goals)`, treating an absent list as empty. A negative difference is malformed. Preserve the native verdict, including dependency failures, limits and unchecked libraries. Top-level failures may have no declaration. Retain the report for session-level details such as an unchecked library. They are outside the first declaration index.
2. **Rattle.** Emit the same index from [driver diagnostics](../rattle/compiler/driver/src/error.rt) before [CLI rendering](../rattle/compiler/cli/src/render.rt). Start with `Error::Undeclared` mapped to `rattle.undeclared`. Preserve the source span, expansion chain and candidate imports in native detail. Use null for unavailable proof or trust information. For passes without a mapping, emit the error with a null code. Never reconstruct a location from stderr.
3. **Hints.** A producer may add an optional `guidance` array of strings for suggested imports, edits or tactics. Keep this separate from evidence. A successful trial or a suggested edit leaves the observed verdict unchanged.

Invalid JSON, an absent report, process termination or a contradictory exit status is a producer failure. Return a transport error with the available status. Never return an empty successful index for these cases. No consumer may infer verification from an empty list. A client requiring complete AnTT checks must inspect the original result, trust and requested scope.

## Compatibility and rollout

Publish a JSON Schema and positive and negative fixtures with the first adapter. Accept additional fields. Preserve unfamiliar codes and verdicts verbatim and treat unknown outcomes as inconclusive. Reject an unknown schema major. Never reuse a retired code for a different finding. Source excerpts, array positions and rendered messages have no stability promise across runs.

Land the AnTT adapter and fixture tests first, then the Rattle emitter with independent tests for macro expansion and imports. Compare text output, native reports and exit status with the option off. Test multibyte offsets, repeated hole names, a failed probe, count-only imports, cached runs, an early stop and a missing report. Check that slicing the primer's bytes above yields `?rest`. Defer incremental updates until a consumer can demonstrate a need.

# Soundness and the trusted base

An index describes a finished check. It cannot admit a declaration or populate a proof cache. The AnTT adapter can consume captured output without running a kernel. The later Rattle emitter touches trusted compiler paths and needs review of its data flow, a soundness argument and a [threat model](../rattle/docs/THREAT_MODEL.md) update. No verdict may depend on rendering, transport success or a suggestion.

# Drawbacks

A client that wants detail must retain the native document. Two representations cost memory. A code registry needs maintenance, and the index alone cannot describe every prover-specific failure.

# Alternatives

Using native reports directly is sufficient for a single AnTT tool. It leaves Rattle clients without a shared way to navigate locations and outcomes. Embedding every term in every entry duplicates large contexts. A live language server would require session management for batch checks.

# Prior art

[rustc JSON](https://doc.rust-lang.org/rustc/json.html) separates spans and diagnostic codes from rendered text. [LSP diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#diagnostic) show how editors use severity and related locations. The [single-build Rattle proposal](https://github.com/anthropics/rattle/pull/108) already explores carrying a diagnostic through the scheduler. Reuse its native build report if available. The shared index adds AnTT goals, trust and explicit missing-detail counts. The [Lean REPL](https://github.com/leanprover-community/repl) exposes unfinished proofs as structured data. AnTT already supplies most of the domain detail in its [report format](../antt/docs/elaborator/s7-report-and-formatter.md).

# Unresolved questions

- Should a Rattle CLI option write a sidecar or use a dedicated subcommand? Decide before the second producer lands.
- Which codes should the first stable registry promise beyond open goals and undeclared names?
- Should a future editor protocol support deltas or continue to replace snapshots?

# Revisions

- 2026-12-19 — First draft.
